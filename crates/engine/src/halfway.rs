//! Models sometimes stop in the middle of their own plan: they say what comes next, and end there. Then the app asks once
//! whether the work goes on. Its words stand in the requests and nowhere else, because in the conversation they would count
//! as the user's. So everything here is read out of the messages alone, and is the same after the app was closed.

use crate::card::{PLAN, State, Step, finished, plan_in};
use domain::chat::{Message, Role};

/// Not a step on the way: whoever writes this is through, or thinks so.
pub fn is_answer(m: &Message) -> bool {
    m.role == Role::Assistant && m.tool_calls.is_empty()
}

/// Where the app has asked. A model never speaks twice by itself.
fn asked(turn: &[Message]) -> impl DoubleEndedIterator<Item = usize> {
    (1..turn.len()).filter(|at| is_answer(&turn[at - 1]) && turn[*at].role == Role::Assistant)
}

fn open(plan: Vec<Step>) -> Vec<Step> {
    plan.into_iter().filter(|s| s.state != State::Done).collect()
}

/// The open steps, when the last answer came before the end of the plan and nobody has asked about it yet. None: it stands.
pub fn left_open(turn: &[Message]) -> Option<Vec<Step>> {
    let answer = turn.last().filter(|m| is_answer(m))?;
    let plan = plan_in(turn);
    let any = |state: State| plan.iter().any(|s| s.state == state);
    // A plan that nobody has begun is what the user wanted to see. And a model that was at the last step is through with it.
    let halfway = any(State::Todo) && (any(State::Doing) || any(State::Done));
    let last_time = asked(turn).next_back().map(|at| finished(&plan_in(&turn[..at])));
    let further = last_time.is_none_or(|done| finished(&plan) > done);
    (halfway && further && !asks_the_user(&answer.text())).then(|| open(plan))
}

/// Whoever ends with a question waits for the user.
fn asks_the_user(text: &str) -> bool {
    let end = text.trim_end().rsplit("\n\n").next().unwrap_or("");
    end.contains(['?', '？', '؟'])
}

/// The answer that stands after all: when it was asked, the model only brought its plan up to date, and that is done.
pub fn settled(turn: &[Message]) -> Option<String> {
    let at = turn.iter().rposition(is_answer)?;
    let since = &turn[at + 1..];
    let only_plan = |m: &Message| match m.role {
        Role::Assistant => m.tool_calls.iter().all(|c| c.name == PLAN),
        _ => m.tool_name.as_deref() == Some(PLAN),
    };
    let over = !since.is_empty() && since.iter().all(only_plan) && open(plan_in(turn)).is_empty();
    over.then(|| turn[at].text())
}

/// What a model gets to see: the messages, and in between what the app has asked. `shown`: the same messages, of which the
/// first ones may be put away.
pub fn with_questions(turn: &[Message], mut shown: Vec<Message>, ask: impl Fn(&[Step]) -> String) -> Vec<Message> {
    let now = turn.last().is_some_and(is_answer).then_some(turn.len());
    let size = shown.len();
    for at in now.into_iter().chain(asked(turn).rev()) {
        // From the end, because that is where both are the same.
        let place = (size + at).checked_sub(turn.len()).filter(|p| *p > 0 && is_answer(&shown[p - 1]));
        if let Some(place) = place {
            shown.insert(place, Message::user(ask(&open(plan_in(&turn[..at])))));
        }
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::chat::ToolCall;
    use serde_json::json;

    /// Steps by their first letter: "x" done, ">" being done, "." still to do.
    fn plan(steps: &str) -> [Message; 2] {
        let state = |c: char| ["done", "doing", "todo"][usize::from(c != 'x') + usize::from(c == '.')];
        let steps: Vec<_> =
            steps.chars().enumerate().map(|(i, c)| json!({ "text": format!("Step {i}"), "state": state(c) })).collect();
        uses(PLAN, json!({ "steps": steps }))
    }
    fn uses(name: &str, args: serde_json::Value) -> [Message; 2] {
        let call = ToolCall { id: domain::ids::new_id("call"), name: name.into(), arguments: args.to_string() };
        let result = Message::tool(&call, "ok");
        [Message { tool_calls: vec![call], ..Message::assistant("") }, result]
    }
    fn says(text: &str) -> [Message; 1] {
        [Message::assistant(text)]
    }
    fn turn(parts: &[&[Message]]) -> Vec<Message> {
        std::iter::once(Message::user("Build it")).chain(parts.iter().flat_map(|p| p.iter().cloned())).collect()
    }
    fn names(turn: &[Message]) -> Option<Vec<String>> {
        left_open(turn).map(|s| s.into_iter().map(|s| s.text).collect())
    }

    #[test]
    fn it_is_asked_only_where_work_stopped_halfway() {
        let stops = |steps: &str, words: &str| names(&turn(&[&plan(steps), &says(words)]));
        let left = |names: &[&str]| Some(names.iter().map(|n| n.to_string()).collect::<Vec<_>>());
        assert_eq!(stops("x>.", "The first one is there."), left(&["Step 1", "Step 2"]));
        assert_eq!(stops("x.", "Next is the second one."), left(&["Step 1"]));
        for (steps, words, why) in [
            ("xx", "All is there.", "it is done"),
            ("x>", "All is there.", "it was at the last step, and forgot to say that it is done"),
            ("...", "This is my plan.", "the user wanted to see a plan"),
            ("x..", "The first one is there.\n\nWhich colour do you want?", "it asks the user"),
            ("x..", "第一步完成了。要继续吗？", "it asks the user"),
        ] {
            assert_eq!(stops(steps, words), None, "{why}");
        }
        assert!(
            stops("x..", "Why? Because it is faster.\n\nNext is the second one.").is_some(),
            "not a question to the user"
        );
        assert_eq!(names(&turn(&[&says("Hello.")])), None);
        assert_eq!(names(&turn(&[&plan("x..")])), None, "it is still at work");
    }

    #[test]
    fn it_is_asked_once_until_the_work_gets_further() {
        let first: &[&[Message]] = &[&plan("x..."), &says("One is there.")];
        let with = |more: &[&[Message]]| names(&turn(&[first, more].concat()));
        assert!(with(&[]).is_some());
        assert_eq!(with(&[&says("I stop here.")]), None);
        assert_eq!(with(&[&uses("read_file", json!({})), &says("I stop here.")]), None);
        assert!(with(&[&plan("xx.."), &says("Two are there.")]).is_some(), "it got further, so it may be asked again");
        assert_eq!(with(&[&plan("xx.."), &says("Two are there."), &says("Enough.")]), None);
    }

    #[test]
    fn an_answer_stands_when_only_the_plan_was_behind() {
        let first: &[&[Message]] = &[&plan("x.."), &says("All is there.")];
        let with = |more: &[&[Message]]| settled(&turn(&[first, more].concat()));
        assert_eq!(with(&[&plan("xxx")]).as_deref(), Some("All is there."));
        assert_eq!(with(&[&plan("xx.")]), None);
        assert_eq!(with(&[&uses("write_file", json!({})), &plan("xxx")]), None, "there is something new to tell");
        assert_eq!(with(&[]), None);
        assert_eq!(settled(&turn(&[&plan("xxx")])), None, "there is no answer yet");
    }

    #[test]
    fn the_question_stands_where_it_was_asked() {
        let ask = |open: &[Step]| format!("open: {}", open.len());
        let all = turn(&[
            &plan("x..."),
            &says("One."),
            &plan("xx.."),
            &says("Two."),
            &uses("read_file", json!({})),
            &plan("xxx."),
            &says("Three."),
        ]);
        let words = |shown: Vec<Message>| -> Vec<String> {
            shown.iter().filter(|m| m.tool_calls.is_empty() && m.role != Role::Tool).map(Message::text).collect()
        };
        let whole = with_questions(&all, all.clone(), ask);
        assert_eq!(words(whole.clone()), ["Build it", "One.", "open: 3", "Two.", "open: 2", "Three.", "open: 1"]);
        assert_eq!(whole.len(), all.len() + 3);
        // The first steps are put away: up to the first answer, and up to the step after it.
        for (upto, seen) in [
            (3, &["Build it [card]", "One.", "open: 3", "Two.", "open: 2", "Three.", "open: 1"][..]),
            (4, &["Build it [card]", "Two.", "open: 2", "Three.", "open: 1"]),
            (6, &["Build it [card]", "Two.", "open: 2", "Three.", "open: 1"]),
            (7, &["Build it [card]", "Three.", "open: 1"]),
        ] {
            let mut shown = vec![Message::user("Build it [card]")];
            shown.extend(all[upto..].iter().cloned());
            assert_eq!(words(with_questions(&all, shown, ask)), seen, "{upto}");
        }
        // One that was never asked stays as it is.
        let plain = turn(&[&uses("read_file", json!({}))]);
        assert_eq!(with_questions(&plain, plain.clone(), ask).len(), plain.len());
    }
}
