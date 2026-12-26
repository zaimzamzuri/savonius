use super::*;
use crate::brain::{NoteInput, State, YOU};
use crate::registry::Home;
use crate::runs::{Ask, Options, Run, Runs};
use crate::testkit::{DAILY, Lab, ended, has_tool, listed, use_tool};
use domain::clock::{MINUTE, ManualClock};
use domain::task::{Mode, RunStatus};
use mock::Reply;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A chat in a project with a model on the user's own computer, and another one there and one in the cloud beside it.
struct Talk {
    lab: Lab,
    clock: Arc<ManualClock>,
    runs: Arc<Runs>,
    model: String,
    project: Option<String>,
    chat: Option<String>,
}

impl Talk {
    async fn with(model: &str) -> Self {
        Self::holding(model, 65_536).await
    }
    /// The model has room for so many tokens.
    async fn holding(model: &str, context: u32) -> Self {
        let clock = ManualClock::at_time("2026-12-25T10:00:00Z");
        let mut lab = Lab::at(clock.clone());
        lab.add_home("home", vec![listed(model, context, "tools"), listed("beta", 65_536, "tools")]).await;
        lab.add("cloud", DAILY, "", vec![listed("big", 128_000, "tools")]).await;
        for id in ["home", "cloud"] {
            lab.mock(id).thinks(|_| Some(Reply::Text("Here you are.".into())));
        }
        let files = [("tea.md", "Green tea\n"), ("price.txt", "12\n")];
        let project = lab.project(&files, "WORKSPACE_WRITE").project.map(|p| p.id.clone());
        let runs = lab.runs();
        Self { lab, clock, runs, model: model.into(), project, chat: None }
    }

    fn will(&self, replies: Vec<Reply>) {
        self.lab.mock("home").will(&self.model, replies);
    }

    /// Asks this model, waits for the end, and gives back everything it was sent for that.
    async fn ask(&mut self, text: &str) -> Vec<Value> {
        self.ask_with(text, self.this()).await
    }
    /// This model and no other.
    fn this(&self) -> Options {
        Options { route_id: Some(self.lab.route_id("home", &self.model)), ..Default::default() }
    }
    async fn ask_with(&mut self, text: &str, options: Options) -> Vec<Value> {
        self.clock.advance(MINUTE);
        let ask = Ask {
            conversation_id: self.chat.clone(),
            project_id: self.project.clone(),
            text: text.into(),
            options,
            ..Default::default()
        };
        let before = self.sent().len();
        self.end(self.runs.ask(&ask).unwrap(), RunStatus::Completed).await;
        self.sent().split_off(before)
    }
    async fn end(&mut self, run: Run, how: RunStatus) -> Run {
        let run = ended(&self.runs, &run.id).await;
        assert_eq!(run.status, how, "{run:?}");
        self.chat.clone_from(&run.conversation_id);
        run
    }

    /// Everything the model was sent so far.
    fn sent(&self) -> Vec<Value> {
        self.lab.mock("home").seen().into_iter().filter(|s| s.path.contains("chat")).map(|s| s.body).collect()
    }
    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.lab.folder.join("project").join(name), text).unwrap();
    }
    fn remove(&self, name: &str) {
        std::fs::remove_file(self.lab.folder.join("project").join(name)).unwrap();
    }
    fn note(&self, text: &str, private: bool) -> Note {
        let new = Note { text: text.into(), source: YOU.into(), private, ..Default::default() };
        self.lab.brain.add(new).unwrap()
    }
    /// Takes back the first step of the answer this message belongs to.
    fn take_back(&self, message: usize) {
        let run = self.lab.chats.messages(self.chat(), None, 100).unwrap()[message].run_id.clone().unwrap();
        let id = self.lab.toolbox.executions(&run).unwrap()[0]["id"].clone();
        let w = self.lab.projects.get(self.project.as_ref().unwrap()).unwrap().workspace().unwrap();
        self.lab.toolbox.undo(id.as_str().unwrap(), &w).unwrap();
    }
    /// Asks the question that is this message once more. What came of it goes.
    async fn ask_again(&mut self, message: usize, options: Options) {
        let n = self.lab.chats.messages(self.chat(), None, 100).unwrap()[message].n;
        let run = self.runs.ask_again(self.chat(), n, Ask { options, ..Default::default() }).unwrap();
        self.end(run, RunStatus::Completed).await;
    }
    /// When the router takes the model at home by itself.
    fn own_models(&self, when: &str) {
        let set = |s: &mut crate::settings::Routing| (s.own_computers, s.avoid) = (when.into(), vec!["beta".into()]);
        self.lab.settings.change(|s| set(&mut s.routing)).unwrap();
    }
    fn chat(&self) -> &str {
        self.chat.as_deref().unwrap()
    }
}

fn messages(body: &Value) -> &[Value] {
    body["messages"].as_array().unwrap()
}
fn system(body: &Value) -> &str {
    messages(body)[0]["content"].as_str().unwrap()
}
/// The last message, which is the question if no work was done on it yet.
fn question(body: &Value) -> String {
    let last = messages(body).last().unwrap();
    assert_eq!(last["role"], "user", "{last}");
    last["content"].as_str().map_or_else(|| last["content"].to_string(), str::to_string)
}
async fn until(what: &str, done: impl Fn() -> bool) {
    for _ in 0..1_000 {
        if done() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("it never came to this: {what}");
}
/// Whether a model that has read `old` only has to read what comes after it.
fn goes_on(new: &Value, old: &Value) -> bool {
    new["tools"] == old["tools"] && messages(new).starts_with(messages(old))
}

#[tokio::test]
async fn the_next_question_comes_after_everything_the_model_has_read() {
    let mut t = Talk::with("alpha").await;
    let note = t.note("The shop is in Ipoh.", false);
    t.will(vec![use_tool("read_file", json!({ "path": "tea.md" })), Reply::Text("It is green tea.".into())]);
    let first = t.ask("What is in the file tea.md?").await.pop().unwrap();
    assert!(system(&first).contains("price.txt") && system(&first).contains(&note.text));

    t.write("milk.txt", "Milk");
    t.remove("price.txt");
    let new = t.note("Milk comes on Mondays.", false);
    let second = t.ask("And now?").await.pop().unwrap();
    assert!(goes_on(&second, &first), "{second:#}");
    let between = &messages(&second)[messages(&first).len()..];
    assert_eq!((between.len(), &between[0]["content"]), (2, &json!("It is green tea.")), "{between:?}");
    let asked = question(&second);
    assert!(asked.starts_with("And now?") && asked.contains("+ milk.txt\n- price.txt"), "{asked}");
    assert!(asked.contains(&new.text) && !asked.contains(&note.text), "only what it does not know: {asked}");

    // What it knows is not told again, and what is no longer true is put right.
    let third = t.ask("Thanks.").await.pop().unwrap();
    assert!(goes_on(&third, &second) && question(&third) == "Thanks.", "{third:#}");
    t.remove("milk.txt");
    t.write("price.txt", "12\n");
    let fourth = t.ask("Is it all as before?").await.pop().unwrap();
    assert!(goes_on(&fourth, &third) && question(&fourth).contains("+ is new, - is gone"), "{fourth:#}");
    assert!(question(&fourth).trim_end().ends_with("nothing"), "{}", question(&fourth));

    // A tool that comes along stands before everything else, so this once it begins anew. After that it stays.
    let fifth = t.ask("Which tables are in the database?").await.pop().unwrap();
    assert!(has_tool(&fifth, "inspect_schema") && !goes_on(&fifth, &fourth));
    assert!(system(&fifth).contains(&new.text), "the short version is read sooner: {}", system(&fifth));
    let sixth = t.ask("And in the other one?").await.pop().unwrap();
    assert!(goes_on(&sixth, &fifth), "{sixth:#}");
}

#[tokio::test]
async fn a_tool_that_was_there_anyway_brings_no_others_along() {
    let mut t = Talk::with("alpha").await;
    // Where there is a repository, the group of this tool has two for Git, too.
    std::fs::create_dir(t.lab.folder.join("project/.git")).unwrap();
    t.will(vec![use_tool("run_tests", json!({})), Reply::Text("There are none yet.".into())]);
    let first = t.ask("Do the tests pass?").await.pop().unwrap();
    assert!(has_tool(&first, "run_tests") && !has_tool(&first, "git_diff"), "{first:#}");
    let second = t.ask("Thanks.").await.pop().unwrap();
    assert!(goes_on(&second, &first), "{second:#}");
}

#[tokio::test]
async fn it_begins_anew_when_something_the_model_has_read_no_longer_holds() {
    let cases = [
        "nothing",
        "the instructions are different",
        "a note is gone",
        "a note says something else",
        "a note is switched off",
        "the note is private now",
        "a step was taken back",
        "a step of the last answer was taken back",
        "the model was loaded anew",
        "another model has answered",
        "a cloud model has answered",
        "the first question was asked again",
        "a cloud model was asked the first question again",
        "a cloud model was asked the last question again",
        "it is switched off",
    ];
    for case in cases {
        let mut t = Talk::with("alpha").await;
        let note = t.note("The shop is in Ipoh.", false);
        let model = t.model.clone();
        let awake = |on: bool| Home { awake: on.then(|| model.clone()).into_iter().collect(), ..Default::default() };
        t.lab.registry.set_home("home", awake(true));
        let write = |name: &str| {
            let step = use_tool("write_file", json!({ "path": name, "content": "Tea" }));
            vec![step, Reply::Text(format!("{name} is written."))]
        };
        t.will(write("list.md"));
        t.ask("Write a list.").await;
        t.will(write("short.md"));
        let old = t.ask("And a short one.").await.pop().unwrap();
        t.clock.advance(MINUTE);
        t.write("later.txt", "x");
        let mut again = None;
        let cloud = Options { route_id: Some(t.lab.route_id("cloud", "big")), ..Default::default() };
        let of_note = |input| t.lab.brain.change(&note.id, &input).unwrap();
        match case {
            // The app hears again and again that it is still there.
            "nothing" => t.lab.registry.set_home("home", awake(true)),
            "the instructions are different" => {
                let input =
                    crate::projects::ProjectInput { instructions: Some("Be brief.".into()), ..Default::default() };
                t.lab.projects.change(t.project.as_ref().unwrap(), &input).unwrap();
            }
            "a note is gone" => t.lab.brain.remove(&note.id).unwrap(),
            "a note says something else" => {
                of_note(NoteInput { text: Some("The shop is in Penang.".into()), ..Default::default() });
            }
            "a note is switched off" => {
                of_note(NoteInput { state: Some(State::Off), ..Default::default() });
            }
            "the note is private now" => {
                of_note(NoteInput { private: Some(true), ..Default::default() });
            }
            "a step was taken back" => t.take_back(0),
            "a step of the last answer was taken back" => t.take_back(4),
            "the model was loaded anew" => {
                t.lab.registry.set_home("home", awake(false));
                t.lab.registry.set_home("home", awake(true));
            }
            "another model has answered" => {
                let beta = Options { route_id: Some(t.lab.route_id("home", "beta")), ..Default::default() };
                assert!(!goes_on(&t.ask_with("What do you say?", beta).await[0], &old));
            }
            "a cloud model has answered" => {
                t.ask_with("What do you say?", cloud).await;
            }
            // With as many steps as before, so that only the messages tell that they are others.
            "a cloud model was asked the first question again" => {
                t.lab.mock("cloud").will("big", write("list.md"));
                t.ask_again(0, cloud).await;
            }
            "a cloud model was asked the last question again" => t.ask_again(4, cloud).await,
            "the first question was asked again" => {
                t.ask_again(0, t.this()).await;
                again = t.sent().pop();
            }
            "it is switched off" => t.lab.settings.change(|s| s.context.read_once = false).map(|_| ()).unwrap(),
            _ => panic!("{case}"),
        }
        let new = match again {
            Some(new) => new,
            None => t.ask("And now?").await.pop().unwrap(),
        };
        assert_eq!(goes_on(&new, &old), case == "nothing", "{case}: {new:#}");
        assert_eq!(system(&new).contains("later.txt"), case != "nothing", "{case}: {}", system(&new));
        assert_eq!(question(&new).contains("later.txt"), case == "nothing", "{case}: {}", question(&new));
        let all = new.to_string();
        if case.starts_with("a note") {
            assert!(!all.contains("The shop is in Ipoh."), "{case}: {all}");
        }
        if case.contains("taken back") {
            assert!(all.contains("Later the user took this back."), "{case}: {all}");
        }
    }
}

#[tokio::test]
async fn finished_steps_that_have_to_be_read_again_are_told_in_short() {
    let mut t = Talk::with("qwen3.5-9b").await;
    let look = || vec![use_tool("read_file", json!({ "path": "long.txt" })), Reply::Text("It is about tea.".into())];
    let steps = |body: &Value| -> Vec<usize> {
        messages(body).iter().filter(|m| m["role"] == "tool").map(|m| m.to_string().len()).collect()
    };
    t.write("long.txt", &"A line about tea.\n".repeat(400));
    t.will(look());
    let first = t.ask("What is in the file long.txt?").await.pop().unwrap();
    t.write("later.txt", "x");
    let second = t.ask("Thanks.").await.pop().unwrap();
    assert!(steps(&first)[0] > 7_000 && steps(&second)[0] < 2_500, "{second:#}");
    assert!(system(&second) == system(&first) && question(&second).contains("+ later.txt"), "{second:#}");
    // Everything before the steps stays as it is, however much of it there is by now.
    t.will(look());
    let third = t.ask("Look again.").await.pop().unwrap();
    let fourth = t.ask("Thanks.").await.pop().unwrap();
    assert!(goes_on(&third, &second), "{third:#}");
    let (old, sizes) = (messages(&second).len(), steps(&fourth));
    assert_eq!(messages(&fourth)[..old], messages(&second)[..]);
    assert!(sizes.len() == 2 && sizes.iter().all(|n| *n < 2_500), "{fourth:#}");
    assert_eq!(fourth.to_string().matches("+ later.txt").count(), 1, "what it was told stays: {fourth:#}");
}

/// When everything is told once more anyway, its words stand in the question that calls it now and nowhere else.
#[tokio::test]
async fn a_skill_that_is_called_again_is_told_once() {
    let mut t = Talk::with("qwen3.5-9b").await;
    let rule = "Boil the water first.";
    let words = |t: &str| Some(t.to_string());
    let tea = crate::skills::Input { name: words("tea"), about: words("Brews tea"), text: words(rule), by_hand: None };
    t.lab.skills.save(None, &tea).unwrap();
    let mut work = vec![];
    for n in 0..4 {
        t.write(&format!("long{n}.txt"), &"A line about tea.\n".repeat(400));
        work.push(use_tool("read_file", json!({ "path": format!("long{n}.txt") })));
    }
    work.push(Reply::Text("They are about tea.".into()));
    t.will(work);
    let first = t.ask("/tea What is in these files?").await;
    let again = t.ask("/tea And now?").await.pop().unwrap();
    assert!(!goes_on(&again, &first[0]), "{again:#}");
    assert!(again.to_string().contains("What is in these files?") && question(&again).contains(rule), "{again:#}");
    assert_eq!(again.to_string().matches(rule).count(), 1, "{again:#}");
}

/// After so much work llama.cpp has let go of the place at the last question.
#[tokio::test]
async fn after_much_work_everything_that_is_read_once_more_is_told_in_short() {
    let mut t = Talk::with("qwen3.5-9b").await;
    for n in 0..8 {
        t.write(&format!("long{n}.txt"), &format!("Line {n} about tea.\n").repeat(400));
    }
    let look = |files: std::ops::Range<usize>, says: &str| -> Vec<Reply> {
        let read = files.map(|n| use_tool("read_file", json!({ "path": format!("long{n}.txt") })));
        read.chain([Reply::Text(says.into())]).collect()
    };
    // The files whose text goes along, all of them in full length or all of them in short.
    let steps = |body: &Value, long: bool| -> String {
        let results = messages(body).iter().filter(|m| m["role"] == "tool").map(Value::to_string);
        let fits = |r: &String| if long { r.len() > 6_000 } else { r.len() < 2_500 };
        results.map(|r| if fits(&r) { r.split_once(".txt").unwrap().0.chars().last().unwrap() } else { '?' }).collect()
    };
    t.will(look(0..4, "They are about tea."));
    let first = t.ask("What is in the first files?").await;
    t.write("later.txt", "x");
    let note = t.note("The tea comes from Ipoh.", false);
    t.will(look(4..8, "These as well."));
    let second = t.ask("Where does the tea come from, and what is in the others?").await;
    let begins = &second[0];
    assert_eq!(steps(first.last().unwrap(), true), "0123");
    assert_eq!(steps(begins, false), "0123");
    assert!(question(begins).contains(&note.text) && question(begins).contains("+ later.txt"), "{begins:#}");
    let long = "I have a letter about it here. ".repeat(1_000);
    let third = t.ask(&format!("Where was the tea from?\n{long}")).await.pop().unwrap();
    // The instructions and the tools stay word for word. Of the first question only the words are left.
    assert_eq!((system(&third), &third["tools"]), (system(&first[0]), &first[0]["tools"]));
    assert_eq!(steps(&third, false), "4567");
    let all = third.to_string();
    assert!(all.contains("They are about tea."), "{third:#}");
    // What stood under a question went with it, so it is said once more.
    let once = |text: &str| all.matches(text).count() == 1 && question(&third).contains(text);
    assert!(once(&note.text) && once("+ later.txt"), "{third:#}");
    // One request alone leaves the place where it is, however long the question is. So now it goes on from there.
    let fourth = t.ask("Thanks.").await.pop().unwrap();
    assert!(goes_on(&fourth, &third), "{fourth:#}");
}

#[tokio::test]
async fn a_question_that_is_asked_in_other_words_takes_the_place_of_the_old_one() {
    let mut t = Talk::with("alpha").await;
    let first = t.ask("What is in the project?").await.pop().unwrap();
    t.write("milk.txt", "Milk");
    let note = t.note("Milk comes on Mondays.", false);
    let write = use_tool("write_file", json!({ "path": "mlik.txt", "content": "Mlik" }));
    t.will(vec![write, Reply::Text("It is written.".into())]);
    let second = t.ask("What about the mlik?").await.remove(0);
    assert!(goes_on(&second, &first) && question(&second).contains(&note.text));
    let n = t.lab.chats.messages(t.chat(), None, 100).unwrap()[2].n;
    let text = "What about the milk?".into();
    let again = t.runs.ask_again(t.chat(), n, Ask { text, options: t.this(), put_back: true, ..Default::default() });
    let again = again.unwrap();
    t.end(again, RunStatus::Completed).await;
    let third = t.sent().pop().unwrap();
    assert!(goes_on(&third, &first) && !third.to_string().contains("mlik"), "{third:#}");
    let asked = question(&third);
    assert!(asked.contains("+ milk.txt") && asked.contains(&note.text), "it is told again: {asked}");
    let fourth = t.ask("Thanks.").await.pop().unwrap();
    assert!(goes_on(&fourth, &third) && question(&fourth) == "Thanks.", "{fourth:#}");
    // What it was told last about the folder stood under a question that is taken back.
    t.write("cocoa.txt", "Cocoa");
    let fifth = question(&t.ask("And the cocoa?").await.pop().unwrap());
    assert!(fifth.contains("+ cocoa.txt\n+ milk.txt"), "{fifth}");
    t.remove("cocoa.txt");
    t.ask("Is it gone?").await;
    t.ask_again(8, t.this()).await;
    let last = question(&t.sent().pop().unwrap());
    assert!(last.contains("Is it gone?") && last.contains("+ milk.txt") && !last.contains("cocoa.txt"), "{last}");
}

#[tokio::test]
async fn a_private_note_is_not_read_on_from_when_the_chat_may_leave_the_house() {
    let mut t = Talk::with("alpha").await;
    // There is room for one note, and the one that fits the question comes first.
    t.lab.settings.change(|s| s.brain.tokens = 16).unwrap();
    t.note("The code of the safe is 4711.", true);
    t.note("Tea comes from the highlands.", false);
    let first = t.ask("What is the code of the safe?").await.pop().unwrap();
    assert!(system(&first).contains("4711"), "{}", system(&first));
    let second = t.ask("Where does the tea come from?").await.pop().unwrap();
    assert!(goes_on(&second, &first), "the chat stays at home: {second:#}");
    let leaves = crate::chats::ConversationInput { at_home: Some(false), ..Default::default() };
    assert!(t.lab.chats.get(t.chat()).unwrap().at_home);
    t.lab.chats.change(t.chat(), &leaves).unwrap();
    let third = t.ask("Does all the tea come from there?").await.pop().unwrap();
    assert!(!system(&third).contains("4711") && !goes_on(&third, &second), "{third:#}");
}

#[tokio::test]
async fn work_that_was_interrupted_goes_on_where_it_was() {
    let mut t = Talk::with("alpha").await;
    t.ask("Hello.").await;
    t.lab.settings.change(|s| (s.agents.model_calls, s.agents.tool_calls) = (3, 9)).unwrap();
    let write = |i: usize| use_tool("write_file", json!({ "path": format!("new{i}.txt"), "content": "x" }));
    t.will(vec![write(0), write(1), Reply::Text("Two are written.".into())]);
    t.clock.advance(MINUTE);
    let ask = Ask {
        conversation_id: t.chat.clone(),
        text: "Write three files.".into(),
        options: t.this(),
        ..Default::default()
    };
    let run = t.runs.ask(&ask).unwrap();
    let run = t.end(run, RunStatus::PartiallyCompleted).await;
    let mut old = t.sent().pop().unwrap();
    // It was told to come to an end, and that is not part of the conversation.
    assert!(question(&old).contains("Use no more tools"), "{old:#}");
    old["messages"].as_array_mut().unwrap().pop();
    t.will(vec![write(2), Reply::Text("All three.".into())]);
    let run = t.runs.resume(&run.id).unwrap();
    t.end(run, RunStatus::Completed).await;
    let sent = t.sent();
    let on = &sent[sent.len() - 2];
    assert!(goes_on(on, &old), "{on:#}");
    assert_eq!(question(on), "Go on.", "the files it wrote itself are no news");
}

#[tokio::test]
async fn a_step_taken_back_while_the_work_rests_is_told_once() {
    let mut t = Talk::with("alpha").await;
    t.lab.settings.change(|s| s.agents.model_calls = 2).unwrap();
    let write = use_tool("write_file", json!({ "path": "new.txt", "content": "x" }));
    t.will(vec![write, Reply::Text("One is written.".into())]);
    let ask =
        Ask { project_id: t.project.clone(), text: "Write two files.".into(), options: t.this(), ..Default::default() };
    let run = t.runs.ask(&ask).unwrap();
    let run = t.end(run, RunStatus::PartiallyCompleted).await;
    let old = t.sent().pop().unwrap();
    t.write("later.txt", "x");
    t.take_back(0);
    let run = t.runs.resume(&run.id).unwrap();
    t.end(run, RunStatus::Completed).await;
    let resumed = t.sent().pop().unwrap();
    assert!(resumed.to_string().contains("Later the user took this back."), "{resumed:#}");
    assert_eq!(system(&resumed), system(&old), "what comes before the step is still as it was");
    let next = t.ask("Thanks.").await.pop().unwrap();
    assert!(goes_on(&next, &resumed), "it knows that: {next:#}");
}

#[tokio::test]
async fn a_model_that_cannot_use_tools_reads_everything_once_as_well() {
    let mut t = Talk::with("alpha").await;
    t.lab.add_home("plain", vec![listed("gamma", 65_536, "")]).await;
    let gamma = Options { route_id: Some(t.lab.route_id("plain", "gamma")), ..Default::default() };
    t.ask_with("What is here?", gamma.clone()).await;
    let first = t.lab.mock("plain").seen().pop().unwrap().body;
    assert!(first["tools"].is_null() && system(&first).contains("price.txt"), "{first:#}");
    t.write("later.txt", "x");
    t.ask_with("And now?", gamma).await;
    let second = t.lab.mock("plain").seen().pop().unwrap().body;
    assert!(goes_on(&second, &first) && question(&second).contains("+ later.txt"), "{second:#}");
}

#[tokio::test]
async fn tools_the_model_has_asked_for_stay_open() {
    let mut t = Talk::with("alpha").await;
    let more = use_tool("more_tools", json!({ "group": "database" }));
    t.will(vec![more, Reply::Text("Which one do you mean?".into())]);
    let first = t.ask("Can you count the orders?").await.pop().unwrap();
    let second = t.ask("The one in the folder.").await.pop().unwrap();
    assert!(has_tool(&second, "inspect_schema") && goes_on(&second, &first), "{second:#}");
}

#[tokio::test]
async fn a_conversation_stays_with_the_model_that_has_read_it() {
    let mut t = Talk::with("alpha").await;
    let mark = |mark: f64| [("all".to_string(), mark)].into_iter().collect();
    t.lab
        .settings
        .change(|s| {
            s.routing.own_computers = "first".into();
            s.routing.ratings = [("alpha".to_string(), mark(0.5)), ("beta".to_string(), mark(0.55))].into();
        })
        .unwrap();
    // The other one is a little better, but it would have to read everything first.
    assert_eq!(t.ask_with("Hello.", Options::default()).await[0]["model"], "beta");
    t.chat = None;
    let first = t.ask("What is here?").await.pop().unwrap();
    t.write("later.txt", "x");
    let second = t.ask_with("And now?", Options::default()).await.pop().unwrap();
    assert!(second["model"] == "alpha" && goes_on(&second, &first), "{second:#}");
    assert!(question(&second).contains("+ later.txt"), "{second:#}");
}

#[tokio::test]
async fn work_taken_up_again_after_another_question_tells_everything_once() {
    for other in [("home", "alpha"), ("cloud", "big")] {
        let mut t = Talk::with("alpha").await;
        t.lab.settings.change(|s| s.agents.model_calls = 2).unwrap();
        let write = |i: usize| use_tool("write_file", json!({ "path": format!("new{i}.txt"), "content": "x" }));
        t.will(vec![write(0), Reply::Text("One is written.".into())]);
        let run = t.runs.ask(&Ask {
            project_id: t.project.clone(),
            text: "Write two files.".into(),
            options: t.this(),
            ..Default::default()
        });
        let run = t.end(run.unwrap(), RunStatus::PartiallyCompleted).await;
        t.lab.settings.change(|s| s.agents.model_calls = 9).unwrap();
        let other = Options { route_id: Some(t.lab.route_id(other.0, other.1)), ..Default::default() };
        t.ask_with("What is the time?", other).await;
        t.will(vec![write(1), Reply::Text("Both are written.".into())]);
        let run = t.runs.resume(&run.id).unwrap();
        t.end(run, RunStatus::Completed).await;
        let resumed = t.sent().pop().unwrap();
        let last = t.ask("Thanks.").await.pop().unwrap();
        for (body, all) in [(&resumed, 4), (&last, 5)] {
            let said = ["Write two files.", "One is written.", "What is the time?", "Go on.", "Both are written."];
            for text in &said[..all] {
                assert_eq!(body["messages"].to_string().matches(text).count(), 1, "{text}: {body:#}");
            }
        }
    }
}

#[tokio::test]
async fn a_cloud_model_that_is_chosen_begins_with_the_short_version() {
    let mut t = Talk::with("alpha").await;
    t.own_models("first");
    assert_eq!(t.ask_with("What is here?", Options::default()).await.len(), 1);
    t.write("later.txt", "x");
    t.own_models("last");
    assert!(t.ask_with("And now?", Options::default()).await.is_empty(), "the cloud is asked");
    let cloud = t.lab.mock("cloud").seen().pop().unwrap().body;
    assert!(system(&cloud).contains("later.txt") && question(&cloud) == "And now?", "{cloud:#}");
}

#[tokio::test]
async fn somebody_else_who_takes_over_gets_the_short_version() {
    let mut t = Talk::with("alpha").await;
    t.own_models("first");
    t.write("long.txt", &"A line about tea.\n".repeat(400));
    t.will(vec![use_tool("read_file", json!({ "path": "long.txt" })), Reply::Text("It is about tea.".into())]);
    let first = t.ask_with("What is in the file long.txt?", Options::default()).await.pop().unwrap();
    let crashed = || Reply::error(500, "This model has crashed.");
    t.will(vec![crashed(), crashed()]);
    let look = || use_tool("list_directory", json!({ "path": "." }));
    t.lab.mock("cloud").will("big", [look(), Reply::Text("Two files.".into())]);
    t.write("later.txt", "x");
    // The first of two tries: after such an error it is asked once more in a simpler form.
    let second = t.ask_with("How many files are there?", Options::default()).await.remove(0);
    assert!(goes_on(&second, &first) && question(&second).contains("+ later.txt"), "{second:#}");
    let cloud = t.lab.mock("cloud").seen().pop().unwrap().body;
    let result = |body: &Value| messages(body).iter().find(|m| m["role"] == "tool").unwrap().to_string().len();
    assert!(result(&second) > 7_000 && result(&cloud) < 2_500, "{} {}", result(&second), result(&cloud));
    // It is told what is in the folder now, and not what has changed there for somebody else.
    assert!(
        system(&cloud).contains("later.txt") && !cloud["messages"].to_string().contains("+ later.txt"),
        "{cloud:#}"
    );
    assert!(t.lab.warm.of(t.chat()).is_some_and(|r| r.route_id == t.lab.route_id("home", "alpha")));
}

#[tokio::test]
async fn somebody_who_holds_less_can_take_over_as_well() {
    let mut t = Talk::with("alpha").await;
    t.lab.add("small", DAILY, "", vec![listed("little", 12_000, "tools")]).await;
    t.lab.mock("small").thinks(|_| Some(Reply::Text("Here you are.".into())));
    t.own_models("first");
    // Nobody waits for the one that has crashed.
    let set = |s: &mut crate::settings::Routing| (s.avoid.push("big".into()), s.max_wait_seconds = 0);
    t.lab.settings.change(|s| set(&mut s.routing).1).unwrap();
    for (i, text) in ["What does part 1 do?", "And part 2?", "And part 3?"].iter().enumerate() {
        t.write(&format!("part{i}.rs"), &code(i, 110));
        let read = use_tool("read_file", json!({ "path": format!("part{i}.rs") }));
        t.will(vec![read, Reply::Text("It works out the bill.".into())]);
        t.ask_with(text, Options::default()).await;
    }
    let crashed = || Reply::error(500, "This model has crashed.");
    t.will(vec![crashed(), crashed()]);
    let own = t.ask_with("Which is the longest?", Options::default()).await.remove(0);
    let taken = t.lab.mock("small").seen().pop().unwrap().body;
    let size = |body: &Value| body["messages"].to_string().len();
    assert!(size(&own) > 20_000 && size(&taken) < 10_000, "{} {}", size(&own), size(&taken));
    assert!(question(&taken).contains("Which is the longest?"), "{taken:#}");
}

#[tokio::test]
async fn what_other_programs_ask_is_not_remembered() {
    let mut t = Talk::with("alpha").await;
    t.ask_with("Hello.", Options { alone: true, ..t.this() }).await;
    assert!(t.lab.warm.of(t.chat()).is_none());
    t.ask("Hello.").await;
    assert!(t.lab.warm.of(t.chat()).is_some());

    // And only a few conversations are.
    let warm = Warm::default();
    let read = |i: usize| Read { conversation_id: i.to_string(), ..Default::default() };
    [0, 1, 2, 0, 3].into_iter().for_each(|i| warm.keep(read(i)));
    let left: Vec<bool> = (0..4).map(|i| warm.of(&i.to_string()).is_some()).collect();
    assert_eq!(left, [true, false, true, true]);
}

#[test]
fn what_has_changed_in_a_folder() {
    assert_eq!(moved("a.txt\nb.txt", "b.txt\nc.txt").as_deref(), Some("+ c.txt\n- a.txt"));
    assert_eq!(moved("(empty)", "c.txt").as_deref(), Some("+ c.txt"));
    assert_eq!(moved("c.txt", "(empty)").as_deref(), Some("- c.txt"));
    assert_eq!(moved("a.txt", "a.txt").as_deref(), Some(""));
    assert_eq!(moved("a.txt\n… and 3 more", "a.txt"), None);
}

/// How many letters of all these requests are new compared with the one before.
fn to_read(all: &[Value]) -> usize {
    let text = |body: &Value| format!("{}{}", body["tools"], body["messages"]);
    let mut before = String::new();
    all.iter()
        .map(|body| {
            let now = text(body);
            let same = now.bytes().zip(before.bytes()).take_while(|(a, b)| a == b).count();
            before = now;
            before.len() - same
        })
        .sum()
}

#[tokio::test]
async fn a_long_job_is_read_once() {
    // Now and then something has to go. That happens rarely, and every time enough of it goes.
    for (context, least, rarely) in [(65_536, 38, 0), (32_768, 34, 3), (16_384, 34, 9)] {
        let all = long_job("alpha", context, true).await;
        let notes = all.iter().filter(|b| by_heart(b)).count();
        assert!(notes <= rarely, "{context}: steps were put away {notes} times");
        if context != 32_768 {
            let (once, anew) = (to_read(&all), to_read(&long_job("alpha", context, false).await));
            assert!(once * 4 < anew * 3, "{context}: {once} letters instead of {anew}");
        }
        let on = all.windows(2).filter(|pair| goes_on(&pair[1], &pair[0])).count();
        assert!(on >= least, "{context}: only {on} of {} go on", all.len());
        let most = context as usize * 4;
        assert!(all.iter().all(|b| b["messages"].to_string().len() < most), "{context}: more than there is room for");
    }
}

/// Requests that have a model write something down about what it has in front of it.
fn by_heart(body: &Value) -> bool {
    body["tool_choice"] == "none" && question(body).contains("There is not much room left")
}

#[tokio::test]
async fn notes_about_the_first_steps_are_written_by_the_model_that_did_them() {
    let all = long_job("alpha", 16_384, true).await;
    let notes: Vec<usize> = (0..all.len()).filter(|i| by_heart(&all[*i])).collect();
    assert!(notes.len() > 2, "{notes:?}");
    for i in notes {
        assert!(goes_on(&all[i], &all[i - 1]), "it has all of that in front of it: {:#}", all[i]);
        assert!(all[i + 1]["messages"].to_string().contains("total_17 is a price times a count"), "{:#}", all[i + 1]);
    }
    assert!(all.iter().all(|b| !b["tools"].is_null()), "nobody else is asked for them");
    // Places in the project that fit a question stay under it, also when the conversation before it is told anew.
    let asked = |b: &Value| {
        let mut mine = messages(b).iter().filter(|m| m["role"] == "user").map(|m| m["content"].to_string());
        mine.rfind(|text| ASKED.iter().any(|a| text.contains(a))).unwrap()
    };
    let places = |question: &str| -> Vec<bool> {
        let about = all.iter().map(asked).filter(|text| text.contains(question));
        about.map(|text| text.contains("A search in the project found these places")).collect()
    };
    let kept: Vec<Vec<bool>> = ASKED.iter().map(|q| places(q)).collect();
    assert!(kept.iter().all(|q| q.iter().all(|there| *there == q[0])), "{kept:?}");
    assert!(kept.iter().any(|q| q[0] && q.len() > 10), "{kept:?}");
    // Where steps are written differently as soon as something is asked after them, it would have to read them all again.
    let all = long_job("qwen3.5-9b", 16_384, true).await;
    let about_steps = |b: &Value| by_heart(b) && question(b).contains("the first steps");
    assert!(all.iter().any(|b| b["tools"].is_null()) && !all.iter().any(about_steps));
}

#[tokio::test]
async fn when_it_writes_nothing_down_somebody_gets_the_steps_in_short() {
    let other = || Reply::Text("Written by somebody else.".into());
    let call = "I have to look first.\n<tool_call>\n<function=read_file>\n<parameter=path>\nnew0.rs\n</parameter>";
    for wrong in
        [Reply::Text(String::new()), Reply::error(400, "This request makes no sense."), Reply::Text(call.into())]
    {
        let mut lab = Lab::empty();
        lab.add_home("home", vec![listed("alpha", 16_384, "tools")]).await;
        lab.add("cloud", DAILY, "", vec![listed("big", 128_000, "")]).await;
        lab.settings.change(|s| s.routing.own_computers = "first".into()).unwrap();
        lab.mock("cloud").thinks(move |_| Some(other()));
        let count = AtomicUsize::new(0);
        let all = the_job(&lab, move |body| match body["tools"].is_null() {
            true => other(),
            false if count.fetch_add(1, Ordering::Relaxed) == 0 => wrong.clone(),
            false => notes(),
        });
        let all = all.await;
        let knows = |body: &Value| body["messages"].to_string().contains("Written by somebody else.");
        assert!(all.iter().any(knows), "the work goes on with what somebody else has written");
        assert!(!all.iter().any(|b| b["messages"].to_string().contains("I have to look first.")));
    }
}

/// Lets every answer be a story of so many sentences.
fn stories(t: &Talk, sentences: usize, by_heart_says: impl Fn() -> Reply + Send + Sync + 'static) {
    let count = AtomicUsize::new(0);
    t.lab.mock("home").thinks(move |body| {
        if body["tools"].is_null() {
            return Some(Reply::Text("A summary by somebody else.".into()));
        }
        if by_heart(body) {
            return Some(by_heart_says());
        }
        let n = count.fetch_add(1, Ordering::Relaxed);
        Some(Reply::Text(format!("Answer {n}. {}", "It is a long story. ".repeat(sentences))))
    });
}

/// Asks these questions, each of them about something new.
async fn questions(t: &mut Talk, which: std::ops::Range<usize>) {
    for i in which {
        t.write(&format!("file{i}.txt"), "x");
        t.ask(&format!("Question {i}?")).await;
    }
}

/// Somebody was asked who does not have the conversation in front of them.
fn somebody_else(t: &Talk) -> bool {
    t.sent().iter().any(|b| b["tools"].is_null())
}

#[tokio::test]
async fn a_long_chat_is_summed_up_by_the_model_that_has_read_it() {
    for (model, context, above) in [("alpha", 16_384, 60_000), ("alpha", 65_536, 8_000), ("qwen3.5-9b", 16_384, 60_000)]
    {
        let mut t = Talk::holding(model, context).await;
        t.lab.settings.change(|s| s.context.summarize_above = above).unwrap();
        stories(&t, 100, || Reply::Text("The user has asked many questions.".into()));
        questions(&mut t, 0..40).await;
        let all = t.sent();
        let sums: Vec<usize> = (0..all.len()).filter(|i| by_heart(&all[*i])).collect();
        assert!((1..6).contains(&sums.len()) && all.len() == 40 + sums.len(), "{context}: {sums:?} of {}", all.len());
        for (i, pair) in all.windows(2).enumerate() {
            let begins_anew = sums.contains(&i);
            assert_eq!(goes_on(&pair[1], &pair[0]), !begins_anew, "{context}: request {}", i + 1);
        }
        for i in sums {
            let (last, new) = (&all[i - 1], &all[i + 1]);
            assert!(messages(new).len() < messages(last).len() && messages(new).len() > 3, "{context}: {new:#}");
            assert!(system(new).contains("The user has asked many questions."), "{}", system(new));
            // What was told under the questions is said by the instructions now.
            let asked = question(new);
            let file = asked.replace("Question ", "file").replace('?', ".txt");
            assert!(asked.len() < 13 && system(new).contains(&file), "{asked}: {}", system(new));
        }
        assert!(all.last().unwrap()["messages"].to_string().contains("Question 38?"));
    }
}

#[tokio::test]
async fn a_long_chat_is_summed_up_after_the_answer_when_it_does_not_work_out_before() {
    let mut t = Talk::holding("alpha", 16_384).await;
    stories(&t, 100, || Reply::error(400, "This request makes no sense."));
    for i in 0..40 {
        questions(&mut t, i..i + 1).await;
        if t.sent().iter().any(by_heart) {
            break;
        }
    }
    until("a summary by somebody else before anything else is asked", || somebody_else(&t)).await;

    // The same when there is no room for the last answer, which a model with this format has to read once more.
    let mut t = Talk::holding("qwen3.5-9b", 16_384).await;
    stories(&t, 100, || Reply::Text("By heart.".into()));
    questions(&mut t, 0..2).await;
    t.will(vec![Reply::Text("It is a long story. ".repeat(1_500))]);
    t.ask("Tell me a very long one.").await;
    t.ask(&"Is this a long question? ".repeat(400)).await;
    until("a summary with the answer that did not fit", || somebody_else(&t)).await;

    // Whoever goes on from what was read does it before the next question, and nobody else has to.
    let mut t = Talk::with("alpha").await;
    t.lab.settings.change(|s| s.context.summarize_above = 4_000).unwrap();
    stories(&t, 280, || Reply::Text("The user has asked three questions.".into()));
    questions(&mut t, 0..4).await;
    assert!(by_heart(&t.sent()[3]) && !somebody_else(&t), "{:#?}", t.sent());
    // A model in the cloud does not go on like that, so there it is done after the answer.
    let mut t = Talk::with("alpha").await;
    t.lab.settings.change(|s| s.context.summarize_above = 4_000).unwrap();
    t.lab.mock("cloud").thinks(|_| Some(Reply::Text("It is a long story. ".repeat(280))));
    let cloud = Options { route_id: Some(t.lab.route_id("cloud", "big")), ..Default::default() };
    for i in 0..3 {
        t.ask_with(&format!("Question {i}?"), cloud.clone()).await;
    }
    let asked = || t.lab.mock("cloud").seen().iter().any(|s| s.body["tools"].is_null());
    until("a summary after the third answer", asked).await;
}

#[tokio::test]
async fn work_that_is_taken_up_again_can_run_out_of_room_as_well() {
    for (model, keeps) in [("alpha", true), ("qwen3.5-9b", false)] {
        let mut t = Talk::holding(model, 16_384).await;
        stories(&t, 100, || Reply::Text("The user has asked many questions.".into()));
        questions(&mut t, 0..8).await;
        (0..4).for_each(|i| t.write(&format!("part{i}.rs"), &code(i, 110)));
        let read = |i: usize| use_tool("read_file", json!({ "path": format!("part{i}.rs") }));
        t.lab.settings.change(|s| s.agents.model_calls = 2).unwrap();
        t.will(vec![read(0), Reply::Text("One is read.".into())]);
        t.clock.advance(MINUTE);
        let ask = Ask {
            conversation_id: t.chat.clone(),
            text: "What do the parts do?".into(),
            options: t.this(),
            ..Default::default()
        };
        let run = t.runs.ask(&ask).unwrap();
        let run = t.end(run, RunStatus::PartiallyCompleted).await;
        t.lab.settings.change(|s| s.agents.model_calls = 9).unwrap();
        t.will(vec![read(1), read(2), read(3), Reply::Text("They work out the bill.".into())]);
        let run = t.runs.resume(&run.id).unwrap();
        t.end(run, RunStatus::Completed).await;
        // Asked after its steps, the second one would have to read them all again. For this they do not matter.
        let all = t.sent();
        let sums: Vec<&Value> = all.iter().filter(|b| by_heart(b)).collect();
        let steps = |b: &Value| messages(b).iter().any(|m| m["role"] == "tool");
        assert!(!sums.is_empty() && sums.iter().all(|b| steps(b) == keeps), "{model}: {sums:#?}");
    }
}

#[tokio::test]
async fn a_long_chat_makes_room_for_several_steps_at_once() {
    let mut t = Talk::holding("alpha", 16_384).await;
    stories(&t, 100, || Reply::Text("The user has asked many questions.".into()));
    questions(&mut t, 0..20).await;
    // Loaded anew it has read nothing. So it gets as much of the chat as there is room for.
    for on in [false, true] {
        let awake = on.then(|| t.model.clone()).into_iter().collect();
        t.lab.registry.set_home("home", Home { awake, ..Default::default() });
    }
    (0..8).for_each(|i| t.write(&format!("part{i}.rs"), &code(i, 60)));
    let count = AtomicUsize::new(0);
    t.lab.mock("home").thinks(move |body| {
        if body["tools"].is_null() || by_heart(body) {
            return Some(notes());
        }
        Some(match count.fetch_add(1, Ordering::Relaxed) {
            n @ 0..8 => use_tool("read_file", json!({ "path": format!("part{n}.rs") })),
            _ => Reply::Text("They work out the bill.".into()),
        })
    });
    let mut all = t.ask("What do the parts do?").await;
    // The summary for the next question begins after the answer, and may have been asked for already.
    all.retain(|body| !body["tools"].is_null());
    let anew = all.windows(2).filter(|pair| !goes_on(&pair[1], &pair[0])).count();
    assert!(all.len() > 8 && anew < 4, "{anew} of {} are read anew", all.len());
}

#[tokio::test]
async fn somebody_else_at_home_has_not_read_it_either() {
    let result = |body: &Value| messages(body).iter().find(|m| m["role"] == "tool").unwrap().to_string().len();
    let mut t = Talk::with("alpha").await;
    t.write("long.txt", &"A line about tea.\n".repeat(400));
    let look = || use_tool("list_directory", json!({ "path": "." }));
    t.will(vec![use_tool("read_file", json!({ "path": "long.txt" })), Reply::Text("It is about tea.".into())]);
    t.ask("What is in the file long.txt?").await;
    // The user picks another one in the middle of the work.
    let slow = std::time::Duration::from_millis(400);
    t.will(vec![Reply::Late(slow, Box::new(look()))]);
    t.clock.advance(MINUTE);
    let ask = Ask {
        conversation_id: t.chat.clone(),
        text: "How many files are there?".into(),
        options: t.this(),
        ..Default::default()
    };
    let run = t.runs.ask(&ask).unwrap();
    until("the first step", || t.sent().len() == 3).await;
    t.runs.change_model(&run.id, Some(&t.lab.route_id("home", "beta"))).unwrap();
    t.end(run, RunStatus::Completed).await;
    let last = t.sent().pop().unwrap();
    assert!(last["model"] == "beta" && result(&last) < 2_500, "{last:#}");

    // But whoever had to do the first step has read all of it by then.
    let mut t = Talk::with("alpha").await;
    t.write("long.txt", &"A line about tea.\n".repeat(400));
    t.will(vec![use_tool("read_file", json!({ "path": "long.txt" })), Reply::Text("It is about tea.".into())]);
    t.ask("What is in the file long.txt?").await;
    let crashed = || Reply::error(500, "This model has crashed.");
    t.will(vec![crashed(), crashed()]);
    t.lab.mock("home").will("beta", [look(), Reply::Text("Three files.".into())]);
    t.lab.settings.change(|s| s.routing.own_computers = "first".into()).unwrap();
    let all = t.ask_with("How many files are there?", Options::default()).await;
    let beta: Vec<&Value> = all.iter().filter(|b| b["model"] == "beta").collect();
    assert!(beta.len() == 2 && result(beta[0]) > 7_000 && goes_on(beta[1], beta[0]), "{all:#?}");
}

#[tokio::test]
async fn long_work_stays_at_home_although_somebody_else_has_more_room() {
    let mut lab = Lab::empty();
    lab.add_home("home", vec![listed("alpha", 16_384, "tools")]).await;
    lab.add("cloud", DAILY, "", vec![listed("big", 128_000, "tools")]).await;
    lab.settings.change(|s| s.routing.own_computers = "first".into()).unwrap();
    assert!(the_job(&lab, |_| notes()).await.len() > 38);
    assert_eq!(lab.mock("cloud").calls_to("big"), 0);
}

/// Something that looks like a program, so that it takes as many tokens as one.
fn code(seed: usize, lines: usize) -> String {
    let line = |i: usize| {
        let (a, b) = ((seed * 31 + i * 7) % 97, (seed * 13 + i * 3) % 89);
        match i % 6 {
            0 => format!(
                "\n/// Works out the part {i} of the bill for basket {seed}.\nfn part_{seed}_{i}(basket: &Basket) -> u64 {{\n"
            ),
            1 => format!("    let total_{a} = basket.price({b}) * basket.count({a});\n"),
            2 => format!("    if total_{a} > {} {{ return total_{a} - basket.rebate({b}); }}\n", a * 100),
            3 => format!("    for (n, item) in basket.items.iter().enumerate().skip({b}) {{\n"),
            4 => format!("        log::debug!(\"item {{n}} of basket {seed}: {{}}\", item.name(\"{b}\"));\n    }}\n"),
            _ => format!("    basket.shipping({a}, {b})\n}}\n"),
        }
    };
    (0..lines).map(line).collect()
}

/// What a model does in this job, one step after the other. None: it is through with the question.
fn step(n: usize) -> Option<Reply> {
    let read = |name: String| use_tool("read_file", json!({ "path": name }));
    let plan = |done: usize| {
        let steps = ["Look around", "Read the parts", "Write the new ones", "Search for leftovers", "Tell the user"];
        let state = |i: usize| ["done", "doing", "todo"][if i < done { 0 } else { usize::from(i > done) + 1 }];
        let steps: Vec<Value> =
            steps.iter().enumerate().map(|(i, t)| json!({ "text": t, "state": state(i) })).collect();
        use_tool("update_plan", json!({ "steps": steps }))
    };
    Some(match n {
        0 => plan(0),
        1 => use_tool("list_directory", json!({ "path": "." })),
        2..=7 => read(format!("part{}.rs", n - 2)),
        8 => plan(2),
        9..=26 => {
            let k = (n - 9) / 3;
            match (n - 9) % 3 {
                0 => use_tool("write_file", json!({ "path": format!("new{k}.rs"), "content": code(50 + k, 50) })),
                1 => use_tool("search_in_files", json!({ "query": format!("total_{}", k * 7 + 3) })),
                _ => read(format!("part{}.rs", 6 + k)),
            }
        }
        27 => plan(5),
        // The second question.
        29 => read("new0.rs".into()),
        30 => use_tool("write_file", json!({ "path": "new0.rs", "content": code(70, 60) })),
        31..=34 => read(format!("new{}.rs", n - 30)),
        35 => use_tool("search_in_files", json!({ "query": "rebate" })),
        // The third. The fourth is answered at once.
        37 => read("new0.rs".into()),
        _ => return None,
    })
}

/// The questions of the long job.
const ASKED: [&str; 4] = [
    "Write the six new parts of the bill after the old ones.",
    "Now make the first part shorter.",
    "What does the first part do now?",
    "Thank you. Is there anything else I should know about the new parts?",
];

/// Every request of a long job, done by this model on the user's own computer that holds so many tokens.
async fn long_job(model: &str, context: u32, read_once: bool) -> Vec<Value> {
    let mut lab = Lab::empty();
    lab.settings.change(|s| s.context.read_once = read_once).unwrap();
    lab.add_home("home", vec![listed(model, context, "tools")]).await;
    the_job(&lab, |_| notes()).await
}

/// What the models write down in the long job.
fn notes() -> Reply {
    Reply::Text("part3.rs works out the bill of basket 3; total_17 is a price times a count (line 40).\n".repeat(12))
}

async fn the_job(lab: &Lab, notes: impl Fn(&Value) -> Reply + Send + Sync + 'static) -> Vec<Value> {
    let parts: Vec<(String, String)> = (0..12).map(|i| (format!("part{i}.rs"), code(i, 110))).collect();
    let parts: Vec<(&str, &str)> = parts.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect();
    let place = lab.project(&parts, "WORKSPACE_WRITE");
    let runs = lab.runs();
    let count = AtomicUsize::new(0);
    lab.mock("home").thinks(move |body| {
        if body["tools"].is_null() || body["tool_choice"] == "none" {
            return Some(notes(body));
        }
        Some(step(count.fetch_add(1, Ordering::Relaxed)).unwrap_or_else(|| {
            Reply::Text("The new parts are written, and nothing that is left over points at the old ones.".into())
        }))
    });
    let mut chat = None;
    for text in ASKED {
        let ask = Ask {
            conversation_id: chat.clone(),
            text: text.into(),
            mode: Some(Mode::Coding),
            project_id: place.project.as_ref().map(|p| p.id.clone()),
            ..Default::default()
        };
        let run = ended(&runs, &runs.ask(&ask).unwrap().id).await;
        assert_eq!(run.status, RunStatus::Completed, "{:?}", runs.detail(&run.id));
        chat = run.conversation_id;
    }
    lab.mock("home").seen().into_iter().filter(|s| s.path.contains("chat")).map(|s| s.body).collect()
}

/// Writes the requests of the job down, to ask a real llama.cpp how much of them it has to read again. "once" is for a model
/// that leaves finished turns as they are, "rewrites" for one that does not, "anew" with the setting switched off. "chat" and
/// "chat-anew" are the same for a long chat without tools.
///
///     REQUESTS_TO=folder cargo test -p engine warm::tests::for_a_real -- --ignored
#[tokio::test]
#[ignore = "writes files for a measurement"]
async fn for_a_real_llama() {
    let folder = std::env::var("REQUESTS_TO").expect("say where to: REQUESTS_TO");
    for context in [16_384, 32_768, 65_536] {
        for (name, model, on) in [("once", "alpha", true), ("rewrites", "qwen3.5-9b", true), ("anew", "alpha", false)] {
            let lines: Vec<String> = long_job(model, context, on).await.iter().map(Value::to_string).collect();
            std::fs::write(format!("{folder}/{name}-{context}.jsonl"), lines.join("\n")).unwrap();
            println!("{name}, {context}: {} requests", lines.len());
        }
    }
    for context in [16_384, 32_768] {
        for (name, on) in [("chat", true), ("chat-anew", false)] {
            let mut t = Talk::holding("alpha", context).await;
            t.lab.settings.change(|s| s.context.read_once = on).unwrap();
            let summary = "The user asks one question after the other, and every answer is a long story.\n".repeat(12);
            stories(&t, 100, move || Reply::Text(summary.clone()));
            questions(&mut t, 0..60).await;
            let lines: Vec<String> = t.sent().iter().map(Value::to_string).collect();
            std::fs::write(format!("{folder}/{name}-{context}.jsonl"), lines.join("\n")).unwrap();
            println!("{name}, {context}: {} requests", lines.len());
        }
    }
}
