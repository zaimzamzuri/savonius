use crate::approvals::Verdict;
use crate::away::{Addresses, Away, Service};
use crate::chats::Stored;
use crate::runs::{RunFilter, Runs};
use crate::shelf::Owner;
use crate::skills::Input;
use crate::testkit::{DAILY, Lab, asked, ended, listed, question, results, use_tool};
use bots::pretend::{self, CHAT, DISCORD, TELEGRAM};
use domain::clock::{DAY, HOUR, ManualClock};
use domain::event::RunEvent;
use domain::ids::new_id;
use domain::route::Sensitivity;
use domain::task::{Mode, RunStatus};
use mock::Reply;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use store::SecretStore;

struct Far {
    lab: Lab,
    runs: Arc<Runs>,
    away: Arc<Away>,
    telegram: pretend::Telegram,
    discord: pretend::Discord,
}

impl Drop for Far {
    fn drop(&mut self) {
        self.away.close();
    }
}

/// What a message at Telegram says, with its signs.
fn html(message: &Value) -> &str {
    message["rich_message"]["html"].as_str().unwrap_or("")
}

/// It says all of this.
#[track_caller]
fn has(message: &Value, words: &[&str]) {
    let said = message["content"].as_str().unwrap_or_else(|| html(message));
    for w in words {
        assert!(said.contains(w), "no \"{w}\" in: {}", said.chars().take(600).collect::<String>());
    }
}

/// What the buttons of a message send, in order.
fn buttons(message: &Value) -> Vec<String> {
    let rows = message["reply_markup"]["inline_keyboard"].as_array().into_iter().flatten();
    rows.flat_map(|r| r.as_array().unwrap()).map(|b| b["callback_data"].as_str().unwrap().to_string()).collect()
}

fn addresses(telegram: &pretend::Telegram, discord: &pretend::Discord) -> Addresses {
    Addresses { telegram: telegram.address.clone(), discord: discord.address.clone() }
}

impl Far {
    async fn new() -> Self {
        Self::of(Lab::with(&[("open", "alpha")]).await).await
    }

    async fn of(lab: Lab) -> Self {
        let (telegram, discord) = (pretend::Telegram::start().await, pretend::Discord::start().await);
        let runs = lab.runs();
        let away = Away::new(runs.clone(), lab.secrets.clone(), "test/1", addresses(&telegram, &discord));
        lab.mock("open").thinks(|b| Some(Reply::Text(format!("You said: {}", asked(b)))));
        Self { lab, runs, away, telegram, discord }
    }

    /// Connected to Telegram, and its owner is known.
    async fn at_telegram() -> Self {
        let far = Self::new().await;
        far.pair().await;
        far
    }

    async fn pair(&self) {
        self.away.connect(Service::Telegram, TELEGRAM).await.unwrap();
        self.telegram.says(&format!("/start {}", self.code()));
        has(&self.telegram.until("sendRichMessage", 1).await[0], &["It works."]);
    }

    fn code(&self) -> String {
        self.away.code().unwrap();
        let state = self.away.state().unwrap();
        state["telegram"]["code"]["link"].as_str().unwrap().split_once("?start=").unwrap().1.to_string()
    }

    /// The next messages that go to Telegram, after so many.
    async fn said(&self, before: usize, more: usize) -> Vec<Value> {
        self.telegram.until("sendRichMessage", before + more).await.split_off(before)
    }

    fn sent(&self) -> usize {
        self.telegram.calls("sendRichMessage").len()
    }

    async fn until(&self, what: &str, mut test: impl FnMut(&Self) -> bool) {
        for _ in 0..1_500 {
            if test(self) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("this never happens: {what}");
    }

    fn conversations(&self) -> Vec<(String, String)> {
        let all = self.lab.chats.list(None, false, None, 50).unwrap();
        all.into_iter().map(|c| (c.id, c.title)).collect()
    }

    fn messages(&self, title: &str) -> Vec<Stored> {
        let all = self.conversations();
        let (id, _) = all.iter().find(|c| c.1 == title).unwrap_or_else(|| panic!("no \"{title}\" in {all:?}"));
        self.lab.chats.messages(id, None, 100).unwrap()
    }

    /// The app is closed and started again. Returns the new one.
    async fn start_again(&self) -> (Arc<Runs>, Arc<Away>) {
        self.away.close();
        let runs = Arc::new(Runs::new(self.lab.start_again()));
        runs.recover().unwrap();
        let away =
            Away::new(runs.clone(), self.lab.secrets.clone(), "test/1", addresses(&self.telegram, &self.discord));
        away.start();
        (runs, away)
    }

    fn count(&self, table: &str) -> i64 {
        self.lab.db.read(|c| Ok(c.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))?)).unwrap()
    }

    /// A project of which chats with a bot may know.
    fn open_project(&self, files: &[(&str, &str)], mode: &str) -> String {
        let scope = self.lab.project(files, mode);
        let id = scope.project.as_ref().unwrap().id.clone();
        self.lab.settings.change(|s| s.away.projects = vec![id.clone()]).unwrap();
        // The one that came with it is not needed.
        self.lab.forget_conversation(scope.conversation_id.as_ref().unwrap()).unwrap();
        id
    }
}

#[tokio::test]
async fn a_chat_that_begins_at_telegram_is_in_the_app_too() {
    let far = Far::at_telegram().await;
    let state = far.away.state().unwrap();
    let t = &state["telegram"];
    assert_eq!(
        (&t["owner"], &t["reached"], &t["open"], &t["trouble"]),
        (&json!("Tea Drinker"), &json!(true), &json!(true), &Value::Null)
    );
    assert_eq!(
        (&t["code"], &t["hint"], &t["link"]),
        (&Value::Null, &json!("ly_0"), &json!("https://t.me/tea_helper_bot"))
    );

    // Somebody writes, and Telegram opens a topic for it.
    far.telegram
        .comes(json!({ "forum_topic_created": { "name": "What", "is_name_implicit": true }, "message_thread_id": 7 }));
    far.telegram.says_in(7, "What is **tea**?");
    let answer = &far.said(1, 1).await[0];
    assert_eq!((&answer["message_thread_id"], &answer["disable_notification"]), (&json!(7), &json!(false)));
    assert!(
        html(answer).contains("You said: What is <b>tea</b>?")
            && html(answer).contains("<footer>alpha at open</footer>"),
        "{answer}"
    );
    // Before that it said that the question has arrived, and gave the topic a better name.
    let first = &far.telegram.calls("sendRichMessageDraft")[0];
    assert!(first["message_thread_id"] == 7 && html(first).contains("Thinking"), "{first}");
    assert_eq!(far.telegram.until("editForumTopic", 1).await[0]["name"], "What is **tea**?");
    // It is an ordinary chat of the app.
    let all = far.messages("What is **tea**?");
    assert_eq!((all.len(), all[0].message.text().as_str()), (2, "What is **tea**?"));

    // The same topic goes on with the same chat, another one begins its own.
    far.telegram.says_in(7, "And coffee?");
    far.said(2, 1).await;
    assert_eq!(far.messages("What is **tea**?").len(), 4);
    let heard = far.lab.mock("open").seen().last().unwrap().body.to_string();
    assert!(heard.contains("What is **tea**?") && heard.contains("And coffee?"), "{heard}");
    far.telegram.comes(json!({ "forum_topic_created": { "name": "Tea shop" }, "message_thread_id": 9 }));
    far.telegram.says_in(9, "Hello");
    assert_eq!(far.said(3, 1).await[0]["message_thread_id"], 9);
    // A name that somebody chose is the name of the chat, and stays.
    assert_eq!((far.messages("Tea shop").len(), far.telegram.calls("editForumTopic").len()), (2, 1));
    far.until("everything is worked off", |f| f.count("bot_letters") == 0).await;
}

/// Nobody else may ask anything, not even learn that there is somebody.
#[tokio::test]
async fn only_the_owner_is_heard() {
    let far = Far::new().await;
    far.away.connect(Service::Telegram, TELEGRAM).await.unwrap();
    far.telegram.says("Hello?");
    far.telegram.says("/start");
    far.until("they were read", |f| {
        f.lab.db.read(|c| Ok(c.query_row("SELECT last_letter FROM bots", [], |r| r.get::<_, Option<i64>>(0))?)).unwrap()
            == Some(502)
    })
    .await;
    assert_eq!((far.sent(), far.count("bot_letters")), (0, 0));

    // As long as the app waits for somebody, whoever says hello learns what to do.
    let code = far.code();
    far.telegram.says("Hello?");
    far.telegram.says("/start");
    far.telegram.says("/start");
    far.telegram.says(&format!("/start {code}"));
    let said = far.said(0, 2).await;
    has(&said[0], &["Send me the code"]);
    has(&said[1], &["It works."]);
    // A code works once.
    let other = json!({ "id": 99, "is_bot": false, "first_name": "Somebody" });
    let from_other = |text: &str| json!({ "text": text, "from": other, "chat": { "id": 99, "type": "private" } });
    far.telegram.comes(from_other(&format!("/start {code}")));
    far.telegram.comes(from_other("What do you know about the owner?"));
    far.telegram.says("It is me");
    let said = far.said(2, 1).await;
    assert!(html(&said[0]).contains("You said: It is me") && said[0]["chat_id"] == 4711);
    assert_eq!((far.sent(), far.conversations().len()), (3, 1));

    // Whoever guesses is shut out after five tries, also with the right one.
    let code = far.code();
    for _ in 0..5 {
        far.telegram.comes(from_other("/start aaaaaaaaaa"));
    }
    far.telegram.comes(from_other(&format!("/start {code}")));
    far.telegram.says("Still me");
    let said = far.said(3, 6).await;
    assert!(said.iter().any(|m| html(m).contains("Still me")), "{said:?}");
    assert_eq!(far.away.state().unwrap()["telegram"]["code"]["lost"], true);
    assert_eq!(far.away.state().unwrap()["telegram"]["owner"], "Tea Drinker");
    // The right one gives the bot to somebody else, and the first owner is a stranger from then on.
    let code = far.code();
    far.telegram.comes(from_other(&format!("{}-{}", code[..5].to_uppercase(), &code[5..])));
    far.said(9, 1).await;
    assert_eq!(far.away.state().unwrap()["telegram"]["owner"], "Somebody");
    far.telegram.says("And now?");
    far.telegram.comes(from_other("I am new"));
    let said = far.said(10, 1).await;
    assert!(said[0]["chat_id"] == 99 && html(&said[0]).contains("I am new"));
}

#[tokio::test]
async fn questions_are_answered_there_and_dangerous_ones_in_the_app() {
    let far = Far::at_telegram().await;
    let project = far.open_project(&[("a.txt", "one\n"), ("b.txt", "x\n")], "ASK_BEFORE_WRITE");
    far.lab.mock("open").thinks(|b| {
        Some(match (results(b), asked(b).contains("Delete")) {
            (0, false) => use_tool("write_file", json!({ "path": "a.txt", "content": "two\n" })),
            (0, true) => use_tool("delete_file", json!({ "path": "b.txt" })),
            _ => Reply::Text("It is done.".into()),
        })
    });
    far.telegram.says("/project");
    let list = far.said(1, 1).await;
    assert_eq!(buttons(&list[0]), [format!("project:{project}"), "project:".into()]);
    far.telegram.presses(&format!("project:{project}"), 55);
    has(&far.telegram.until("editMessageText", 1).await[0], &["works in project now"]);

    far.telegram.says("Change a.txt");
    let q = &far.said(2, 1).await[0];
    let id = question(&far.lab).await.id;
    assert!(html(q).contains("-one") && html(q).contains("+two"), "{q}");
    assert_eq!(buttons(q), [format!("yes:{id}"), format!("no:{id}")]);
    // Somebody else cannot press it.
    far.telegram.presses_as(99, &format!("yes:{id}"), 3);
    far.telegram.presses(&format!("yes:{id}"), 3);
    has(&far.said(3, 1).await[0], &["It is done."]);
    assert_eq!(far.lab.file("a.txt"), "two\n");
    let changed = far.telegram.until("editMessageText", 2).await;
    assert!(html(&changed[1]).contains("<b>Allowed.</b>") && buttons(&changed[1]).is_empty(), "{}", changed[1]);
    assert_eq!(far.telegram.calls("answerCallbackQuery").len(), 2, "one for the project, one for the yes");

    // Deleting something takes a yes in the app.
    far.telegram.says("Delete b.txt");
    let q = &far.said(4, 1).await[0];
    let id = question(&far.lab).await.id;
    assert!(html(q).contains("needs your yes in the app itself") && buttons(q) == [format!("no:{id}")], "{q}");
    far.telegram.presses(&format!("yes:{id}"), 4);
    let words = far.telegram.until("answerCallbackQuery", 3).await[2]["text"].to_string();
    assert!(words.contains("in the app itself") && far.lab.file("b.txt") == "x\n", "{words}");
    far.lab.approvals.resolve(&id, Verdict { yes: true, ..Default::default() }).unwrap();
    has(&far.said(5, 1).await[0], &["It is done."]);
    assert!(far.lab.file("b.txt").starts_with('('));

    // The project is taken back: nothing of it goes there any more.
    far.lab.settings.change(|s| s.away.projects.clear()).unwrap();
    let asked = far.lab.mock("open").seen().len();
    far.telegram.says("What is in a.txt?");
    let said = &far.said(6, 1).await[0];
    assert!(html(said).contains("not open to Telegram"), "{said}");
    assert_eq!(far.lab.mock("open").seen().len(), asked);
    far.telegram.presses(&format!("project:{project}"), 55);
    let words = far.telegram.until("answerCallbackQuery", 4).await[3]["text"].to_string();
    assert!(words.contains("not open to bots any more"), "{words}");
}

#[tokio::test]
async fn a_project_whose_text_is_private_never_goes_there() {
    let far = Far::at_telegram().await;
    let id = far.open_project(&[], "ASK_BEFORE_WRITE");
    let input = crate::projects::ProjectInput { sensitivity: Some(Sensitivity::Private), ..Default::default() };
    far.lab.projects.change(&id, &input).unwrap();
    far.telegram.says("/project");
    has(&far.said(1, 1).await[0], &["No project is open to bots"]);
}

#[tokio::test]
async fn a_chat_that_has_used_private_notes_goes_on_in_the_app_only() {
    let far = Far::at_telegram().await;
    let slow = Reply::Late(Duration::from_millis(1_500), Box::new(Reply::Text("The shop makes 3,000 a month.".into())));
    far.lab.mock("open").will("alpha", [slow]);
    far.telegram.says("How is the shop doing?");
    far.until("it is asked", |f| f.lab.mock("open").calls_to("alpha") == 1).await;
    let (chat, _) = far.conversations().remove(0);
    let at_home = |yes: bool| {
        let input = crate::chats::ConversationInput { at_home: Some(yes), ..Default::default() };
        far.lab.chats.change(&chat, &input).unwrap();
    };
    at_home(true);
    // The answer that was under way stays in the app, and nothing more is asked from there.
    let said = far.said(1, 1).await;
    has(&said[0], &["stays on your PCs", "Go on with it in the app", "/new"]);
    assert!(!html(&said[0]).contains("3,000"), "{}", html(&said[0]));
    far.telegram.says("And last month?");
    has(&far.said(2, 1).await[0], &["stays on your PCs"]);
    assert_eq!(far.lab.mock("open").calls_to("alpha"), 1);
    // The user lets it go again.
    at_home(false);
    far.telegram.says("And last month?");
    has(&far.said(3, 1).await[0], &["You said: And last month?"]);
}

#[tokio::test]
async fn a_chat_that_goes_to_a_website_by_hand_goes_on_in_the_app_only() {
    let far = Far::at_telegram().await;
    far.telegram.says("Which tea is green?");
    has(&far.said(1, 1).await[0], &["You said: Which tea is green?"]);
    let (chat, _) = far.conversations().remove(0);
    let pick = |route: &str| {
        let input = crate::chats::ConversationInput { route_id: Some(route.into()), ..Default::default() };
        far.lab.chats.change(&chat, &input).unwrap();
    };
    pick("web:chatgpt");
    far.telegram.says("And black?");
    has(&far.said(2, 1).await[0], &["This chat goes on at ChatGPT, by hand", "in the app"]);
    assert!(far.lab.errands.open().unwrap().is_empty(), "nobody would see the text there");
    pick("");
    far.telegram.says("And black?");
    has(&far.said(3, 1).await[0], &["You said: And black?"]);
}

#[tokio::test]
async fn a_second_question_waits_and_stop_stops() {
    let far = Far::at_telegram().await;
    let late = |text: &str| Reply::Late(Duration::from_millis(1_500), Box::new(Reply::Text(text.into())));
    far.lab.mock("open").will("alpha", [late("The first."), Reply::Text("The second.".into())]);
    far.telegram.says("One");
    far.until("it is asked", |f| f.lab.mock("open").calls_to("alpha") == 1).await;
    far.telegram.says("Two");
    let said = far.said(1, 3).await;
    assert!(html(&said[0]).contains("when the answer above is done") && said[0]["disable_notification"] == true);
    assert!(html(&said[1]).contains("The first.") && html(&said[2]).contains("The second."));
    assert_eq!(far.messages("One").len(), 4);

    // Three ways to stop: the command, Telegram's own button, and the one of the app.
    for way in 0..3 {
        far.lab.mock("open").will("alpha", [Reply::Hang("Once upon a time".into())]);
        let (sent, drafts) = (far.sent(), far.telegram.calls("sendRichMessageDraft").len());
        far.telegram.says("Tell me a story");
        far.until("words are shown", |f| {
            f.telegram.calls("sendRichMessageDraft")[drafts..].iter().any(|d| html(d).contains("Once upon"))
        })
        .await;
        let run = far.runs.list(&RunFilter::default()).unwrap().remove(0);
        match way {
            0 => far.telegram.says("/stop"),
            1 => {
                let draft = far.telegram.calls("sendRichMessageDraft").last().unwrap()["draft_id"].as_i64().unwrap();
                far.telegram.stops(draft)
            }
            _ => {
                far.runs.stop(&run.id).unwrap();
                0
            }
        };
        let end = &far.said(sent, 1).await[0];
        assert!(html(end).contains("Once upon a time") && html(end).contains("Stopped."), "{way}: {end}");
        assert_eq!(ended(&far.runs, &run.id).await.status, RunStatus::Cancelled);
    }
    far.until("the last one is written down", |f| f.runs.at_work() == 0).await;
    let sent = far.sent();
    far.telegram.says("/stop");
    has(&far.said(sent, 1).await[0], &["Nothing is being written here"]);
}

/// Without topics there is one chat at a time. What waits for the old one stays with it.
#[tokio::test]
async fn a_new_chat_begins_while_another_answer_is_written() {
    let far = Far::new().await;
    far.telegram.topics(false);
    far.pair().await;
    let late = |text: &str| Reply::Late(Duration::from_millis(2_500), Box::new(Reply::Text(text.into())));
    far.lab.mock("open").thinks(move |b| {
        Some(match asked(b).as_str() {
            "One" => late("Answer one."),
            other => Reply::Text(format!("You said: {other}")),
        })
    });
    far.telegram.says("One");
    far.until("it is asked", |f| f.lab.mock("open").calls_to("alpha") == 1).await;
    far.telegram.says("Two");
    has(&far.said(1, 1).await[0], &["when the answer above is done"]);
    far.telegram.says("/new Three");
    let said = far.said(2, 3).await;
    let texts: Vec<&str> = said.iter().map(html).collect();
    assert!(
        texts[0].contains("You said: Three") && texts[1].contains("Answer one.") && texts[2].contains("You said: Two"),
        "{texts:?}"
    );
    assert_eq!((far.messages("Three").len(), far.messages("One").len()), (2, 4));
    // From now on it is the new one, until somebody chooses the old one.
    far.telegram.says("Four");
    far.said(5, 1).await;
    assert_eq!(far.messages("Three").len(), 4);
    far.telegram.says("/chats");
    let list = &far.said(6, 1).await[0];
    let old = far.conversations().into_iter().find(|c| c.1 == "One").unwrap().0;
    assert_eq!(buttons(list), [format!("open:{old}")]);
    far.telegram.presses(&format!("open:{old}"), 9);
    has(&far.telegram.until("editMessageText", 1).await[0], &["You are in &quot;One&quot; again"]);
    far.telegram.says("Five");
    far.said(7, 1).await;
    assert_eq!((far.messages("Three").len(), far.messages("One").len()), (4, 6));
    far.telegram.says("/new");
    has(&far.said(8, 1).await[0], &["What do you want to know?"]);
}

#[tokio::test]
async fn with_topics_a_new_chat_gets_one_of_its_own() {
    let far = Far::at_telegram().await;
    far.telegram.says("/new Why is the sky blue?");
    let said = far.said(1, 2).await;
    assert_eq!(far.telegram.calls("createForumTopic")[0]["name"], "Why is the sky blue?");
    let link = said.iter().find(|m| m["message_thread_id"].is_null()).unwrap();
    let answer = said.iter().find(|m| m["message_thread_id"] == 100).unwrap();
    assert!(html(link).contains("https://t.me/tea_helper_bot/100"), "{link}");
    assert!(html(answer).contains("You said: Why is the sky blue?"));
    far.telegram.says("/new");
    let said = far.said(3, 2).await;
    assert!(html(&said[1]).contains("What do you want to know?") && said[1]["message_thread_id"] == 101);
    far.telegram.says_in(101, "Something else");
    far.said(5, 1).await;
    assert_eq!(far.telegram.until("editForumTopic", 1).await[0]["name"], "Something else");
    far.telegram.says("/chats");
    let list = &far.said(6, 1).await[0];
    assert!(html(list).contains("/100") && html(list).contains("/101") && buttons(list).is_empty(), "{list}");
    // The mode of a chat, chosen before and after it begins.
    far.telegram.says_in(200, "/mode");
    let list = &far.said(7, 1).await[0];
    assert!(html(list).contains("works as Smart") && buttons(list).len() == 4, "{list}");
    let press = json!({ "message_id": 5, "message_thread_id": 200, "chat": { "id": 4711, "type": "private" } });
    let _ = press;
    far.telegram.says("/help");
    has(&far.said(8, 1).await[0], &["/project"]);
    far.telegram.says("/nonsense");
    has(&far.said(9, 1).await[0], &["I do not know /nonsense"]);
    // Not everything with a stroke is a command.
    far.telegram.says("/etc/hosts is what?");
    has(&far.said(10, 1).await[0], &["You said: /etc/hosts is what?"]);
}

#[tokio::test]
async fn a_skill_is_called_there_by_its_name_alone() {
    let far = Far::at_telegram().await;
    let words = |t: &str| Some(t.to_string());
    let tea =
        Input { name: words("tea"), about: words("Brews tea"), text: words("Boil the water first."), by_hand: None };
    far.lab.skills.save(None, &tea).unwrap();
    far.telegram.says("/tea");
    has(&far.said(1, 1).await[0], &["You said: /tea", "Boil the water first."]);
    far.telegram.says("/coffee");
    has(&far.said(2, 1).await[0], &["I do not know /coffee"]);
    // One that cannot be used right now says why, and what the user can do.
    far.lab.skills.switch("tea", false).unwrap();
    far.telegram.says("/tea");
    has(&far.said(3, 1).await[0], &["is switched off", "Tools &gt; Skills"]);
    let cake = [(".claude/skills/cake/SKILL.md", "---\ndescription: Bakes\n---\nUse flour.")];
    let project = far.open_project(&cake, "READ_ONLY");
    far.telegram.says("/cake");
    has(&far.said(4, 1).await[0], &["I do not know /cake"]);
    far.telegram.says("/project");
    far.said(5, 1).await;
    far.telegram.presses(&format!("project:{project}"), 5);
    far.telegram.until("editMessageText", 1).await;
    far.telegram.says("/cake");
    has(&far.said(6, 1).await[0], &["waits for your yes"]);
    // What the bot knows itself is no question, whatever the skills are called.
    let help = Input { name: words("help"), about: words("Helps"), text: words("Call the doctor."), by_hand: None };
    far.lab.skills.save(None, &help).unwrap();
    far.telegram.says("/help");
    has(&far.said(7, 1).await[0], &["/project"]);
}

#[tokio::test]
async fn a_skill_of_the_project_that_was_chosen_first_is_called_as_well() {
    let far = Far::new().await;
    far.telegram.topics(false);
    let cake = [(".claude/skills/cake/SKILL.md", "---\ndescription: Bakes\n---\nUse flour.")];
    let project = far.open_project(&cake, "READ_ONLY");
    far.pair().await;
    far.telegram.says("/project");
    far.said(1, 1).await;
    far.telegram.presses(&format!("project:{project}"), 5);
    far.telegram.until("editMessageText", 1).await;
    assert!(far.conversations().is_empty());
    far.telegram.says("/cake");
    has(&far.said(2, 1).await[0], &["waits for your yes"]);
}

#[tokio::test]
async fn the_mode_is_chosen_there() {
    let far = Far::new().await;
    far.telegram.topics(false);
    far.lab.settings.change(|s| s.away.mode = Some(Mode::Instant)).unwrap();
    far.pair().await;
    far.telegram.says("One");
    far.said(1, 1).await;
    let mode = |f: &Far| f.lab.chats.get(&f.conversations()[0].0).unwrap().mode;
    assert_eq!(mode(&far), Mode::Instant);
    far.telegram.presses("mode:coding", 5);
    has(&far.telegram.until("editMessageText", 1).await[0], &["works as Coding"]);
    assert_eq!(mode(&far), Mode::Coding);
    // Before a chat begins, it is kept for it.
    far.telegram.says("/new");
    far.said(2, 1).await;
    far.telegram.presses("mode:smart", 5);
    far.telegram.until("editMessageText", 2).await;
    far.telegram.says("Two");
    far.said(3, 1).await;
    let new = far.conversations().into_iter().find(|c| c.1 == "Two").unwrap().0;
    assert_eq!(far.lab.chats.get(&new).unwrap().mode, Mode::Smart);
}

#[tokio::test]
async fn files_come_in_and_pictures_go_out() {
    let far = Far::at_telegram().await;
    far.telegram.file("plan", b"Buy green tea.");
    far.lab.mock("open").thinks(|b| {
        let seen = b.to_string();
        Some(Reply::Late(
            Duration::from_millis(800),
            Box::new(Reply::Text(format!("Tea: {}", seen.contains("Buy green tea.")))),
        ))
    });
    let file = |id: &str, size: u64| json!({ "file_id": id, "file_name": "plan.txt", "mime_type": "text/plain", "file_size": size });
    far.telegram.comes(json!({ "document": file("plan", 14), "caption": "What should I buy?" }));
    far.until("it is asked", |f| f.lab.mock("open").calls_to("alpha") == 1).await;
    // A tool makes a picture in the meantime.
    let run = far.runs.list(&RunFilter::default()).unwrap().remove(0);
    let owner = Owner { run_id: Some(run.id), ..Default::default() };
    far.lab.shelf.add(&owner, "tea.png", "image/png", b"\x89PNG tea").unwrap();
    far.lab.shelf.add(&owner, "log.txt", "text/plain", b"not for the user").unwrap();
    has(&far.said(1, 1).await[0], &["Tea: true"]);
    let picture = &far.telegram.until("sendPhoto", 1).await[0]["form"];
    assert!(picture.as_str().unwrap().contains("tea.png") && far.telegram.calls("sendDocument").is_empty());

    // One that does not come: the question is not asked without it.
    let asked = far.lab.mock("open").seen().len();
    far.telegram.comes(json!({ "document": file("gone", 14), "caption": "And this?" }));
    has(&far.said(2, 1).await[0], &["I could not get plan.txt"]);
    far.telegram.comes(json!({ "document": file("plan", 30 << 20), "caption": "And this?" }));
    has(&far.said(3, 1).await[0], &["larger than 20 MB"]);
    far.telegram.comes(json!({ "sticker": { "file_id": "s" } }));
    has(&far.said(4, 1).await[0], &["but not this"]);
    assert_eq!((far.lab.mock("open").seen().len(), far.count("bot_letters")), (asked, 0));
}

/// A message and the one that was passed on with it come one after the other, and so do the pieces of a long one.
#[tokio::test]
async fn what_belongs_together_is_one_question() {
    let far = Far::at_telegram().await;
    far.telegram.comes(json!({ "text": "What does this mean?", "date": 1_800_000_000 }));
    far.telegram.comes(json!({ "text": "Tea is ready", "date": 1_800_000_001 }));
    has(&far.said(1, 1).await[0], &["What does this mean?"]);
    let mine = far.messages("What does this mean?");
    assert_eq!((mine.len(), mine[0].message.text().as_str()), (2, "What does this mean?\n\nTea is ready"));
    let long = "Tea is a drink. ".repeat(250);
    far.telegram.comes(json!({ "text": long, "date": 1_800_000_100 }));
    far.telegram.comes(json!({ "text": "This is its end.", "date": 1_800_000_102 }));
    far.said(2, 1).await;
    assert!(far.messages("What does this mean?")[2].message.text().ends_with("drink.\n\nThis is its end."));
    // These have nothing to do with each other, also if they come at the same moment because the app was closed.
    far.telegram.comes(json!({ "text": "One", "date": 1_800_000_200 }));
    far.telegram.comes(json!({ "text": "Two", "date": 1_800_000_300 }));
    far.until("both are answered", |f| f.messages("What does this mean?").len() == 8).await;
}

#[tokio::test]
async fn after_a_start_nothing_is_lost_and_nothing_is_told_twice() {
    let far = Far::at_telegram().await;
    let late = Reply::Late(Duration::from_millis(1_200), Box::new(Reply::Text("Here it is.".into())));
    far.lab.mock("open").will("alpha", [late]);
    far.telegram.says("One");
    far.until("it is asked", |f| f.lab.mock("open").calls_to("alpha") == 1).await;
    // The bot rests, but the answer still comes.
    far.away.close();
    let run = far.runs.list(&RunFilter::default()).unwrap().remove(0);
    ended(&far.runs, &run.id).await;
    // Somebody writes while the app is closed.
    far.telegram.says("Two");
    let before = far.sent();
    let (runs, away) = far.start_again().await;
    let said = far.said(before, 2).await;
    let texts: Vec<&str> = said.iter().map(html).collect();
    assert!(
        texts.iter().any(|t| t.contains("Here it is.")) && texts.iter().any(|t| t.contains("You said: Two")),
        "{texts:?}"
    );
    assert_eq!(far.messages("One").len(), 4);

    // The app is closed in the middle of an answer. Then it asks whether it should go on.
    far.lab.mock("open").will("alpha", [Reply::Hang("I begin".into())]);
    far.telegram.says("Three");
    far.until("it is asked", |f| f.lab.mock("open").calls_to("alpha") == 3).await;
    let run = runs.list(&RunFilter::default()).unwrap().remove(0);
    away.close();
    let sent = far.sent();
    let (_, away) = far.start_again().await;
    let asks = &far.said(sent, 1).await[0];
    assert!(html(asks).contains("nothing runs twice") && buttons(asks) == [format!("go:{}", run.id)], "{asks}");
    far.telegram.presses(&format!("go:{}", run.id), 7);
    has(&far.said(sent + 1, 1).await[0], &["You said: Three"]);

    // It was closed at the very moment of asking.
    far.until("all is worked off", |f| f.count("bot_letters") == 0).await;
    away.close();
    let what = json!({ "Words": { "text": "Four", "files": [], "group": null, "press": null } }).to_string();
    let sql = "INSERT INTO bot_letters(service, id, place, what_json, sent_at, came_at, begun) VALUES ('telegram', 9000, '4711', ?1, 1, 1, 1)";
    far.lab.db.write(|tx| Ok(tx.execute(sql, [what])?)).unwrap();
    let (sent, asked) = (far.sent(), far.lab.mock("open").seen().len());
    let (_, away) = far.start_again().await;
    has(&far.said(sent, 1).await[0], &["please send it again"]);
    assert_eq!((far.lab.mock("open").seen().len(), far.count("bot_letters")), (asked, 0));
    away.close();
}

#[tokio::test]
async fn an_answer_that_waits_for_its_allowance_comes_later() {
    let clock = ManualClock::at(1_798_000_000_000);
    let mut lab = Lab::at(clock.clone());
    lab.add("open", DAILY, "", vec![listed("alpha", 128_000, "tools")]).await;
    let far = Far::of(lab).await;
    far.pair().await;
    far.lab.mock("open").will("alpha", [Reply::limited("Rate limit exceeded: free requests per day", 7_200)]);
    far.telegram.says("Hello there");
    far.until("it was read", |f| f.count("bot_letters") == 1).await;
    clock.advance(1_000);
    let waits = &far.said(1, 1).await[0];
    let run = far.runs.list(&RunFilter::default()).unwrap().remove(0);
    assert!(html(waits).contains("It goes on by itself"), "{waits}");
    assert_eq!(buttons(waits), [format!("go:{}", run.id), format!("stop:{}", run.id)]);
    clock.advance(2 * HOUR + 300_000);
    assert_eq!(far.runs.tick().unwrap(), 1);
    has(&far.said(2, 1).await[0], &["You said: Hello there"]);
    // Telegram's numbers begin somewhere else after a week, so the last one is not asked for then.
    clock.advance(8 * DAY);
    far.lab.settings.change(|s| s.routing.max_wait_seconds = 0).unwrap();
    let state = far.away.state().unwrap();
    assert_eq!(state["telegram"]["chats"], 1);
}

#[tokio::test]
async fn at_discord_only_the_owner_of_the_app_is_heard() {
    let far = Far::new().await;
    // This was not meant for the app.
    far.discord.says("Is anybody there?");
    far.away.connect(Service::Discord, DISCORD).await.unwrap();
    let send = format!("POST /channels/{CHAT}/messages");
    let hello = &far.discord.until(&send, 1).await[0];
    assert!(hello["content"].as_str().unwrap().contains("**It works.**"), "{hello}");
    let state = far.away.state().unwrap();
    let d = &state["discord"];
    assert_eq!((&d["owner"], &d["reached"], &d["public"]), (&json!("Tea Drinker"), &json!(true), &json!(true)));
    assert_eq!(d["link"], "https://discord.com/oauth2/authorize?client_id=777&scope=bot");
    far.until("the line is open", |f| f.away.state().unwrap()["discord"]["open"] == true).await;

    far.discord.comes(json!({ "content": "I am somebody else", "author": { "id": "99", "username": "x" } }));
    far.discord.says("What is tea?");
    // First a message that shows how far it is, without a sound. The answer is a new one, so that the telephone rings.
    let all = far.discord.until(&send, 3).await;
    assert_eq!((&all[1]["flags"], &all[1]["components"][0]["components"][0]["label"]), (&json!(4_100), &json!("Stop")));
    assert!(all[1]["content"].as_str().unwrap().contains("-# Thinking"), "{}", all[1]);
    let answer = all[2]["content"].as_str().unwrap();
    assert!(
        answer.contains("You said: What is tea?") && answer.contains("-# alpha at open") && all[2]["flags"] == 4,
        "{answer}"
    );
    far.until("the first one is gone", |f| {
        f.lab
            .db
            .read(|c| {
                Ok(c.query_row("SELECT count(*) FROM bot_answers WHERE open = 0 AND note IS NULL", [], |r| {
                    r.get::<_, i64>(0)
                })?)
            })
            .unwrap()
            == 1
    })
    .await;
    assert_eq!(far.conversations().len(), 1);

    // A command of Discord's own list is answered where it was given.
    far.discord.command("new", Some("What is coffee?"));
    let all = far.discord.until(&send, 4).await;
    has(&all[3], &["You said: What is coffee?"]);
    assert_eq!(far.messages("What is coffee?").len(), 2);

    // What was written while the app was closed is read after the start, but nothing twice.
    far.until("all is told", |f| f.count("bot_letters") == 0).await;
    far.away.close();
    tokio::time::sleep(Duration::from_millis(200)).await;
    far.discord.says("Are you there?");
    let before = far.discord.calls(&send).len();
    let (_, away) = far.start_again().await;
    let all = far.discord.until(&send, before + 2).await;
    assert!(all.iter().skip(before).any(|m| m["content"].as_str().unwrap().contains("You said: Are you there?")));
    assert_eq!(far.messages("What is coffee?").len(), 4);
    away.close();
}

#[tokio::test]
async fn a_bot_at_discord_first_has_to_be_let_in() {
    let far = Far::new().await;
    let send = format!("POST /channels/{CHAT}/messages");
    far.discord.refuse(&send, 403, 50_278, "Cannot send messages to this user due to having no mutual guilds", 2);
    far.away.connect(Service::Discord, DISCORD).await.unwrap();
    assert_eq!(far.away.state().unwrap()["discord"]["reached"], false);
    assert_eq!(far.away.hello().await, Ok(false));
    assert_eq!(far.away.hello().await, Ok(true));
    assert_eq!(far.away.hello().await, Ok(true));
    assert_eq!(far.discord.calls(&send).len(), 3, "it says hello once");
    assert_eq!(far.away.state().unwrap()["discord"]["reached"], true);
}

#[tokio::test]
async fn a_token_that_is_refused_changes_nothing_and_one_that_goes_leaves_nothing() {
    let far = Far::at_telegram().await;
    let wrong = "123456:BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB";
    for (token, words) in
        [("", "Paste the token"), ("abc", "does not know this token"), (wrong, "does not know this token")]
    {
        let why = far.away.connect(Service::Telegram, token).await.unwrap_err();
        assert!(why.contains(words) && !why.contains("BBBB"), "{why}");
    }
    far.telegram.says("Still there?");
    has(&far.said(1, 1).await[0], &["Still there?"]);
    // The same bot with a new token keeps its owner.
    far.away.connect(Service::Telegram, TELEGRAM).await.unwrap();
    far.telegram.says("And now?");
    far.said(2, 1).await;
    assert_eq!(far.messages("Still there?").len(), 4);

    assert!(!far.lab.redactor.clean(&format!("it is {TELEGRAM}")).contains(TELEGRAM));
    far.until("all is told", |f| f.count("bot_letters") == 0).await;
    far.away.disconnect(Service::Telegram).await.unwrap();
    assert_eq!(
        (far.count("bots"), far.count("bot_answers"), far.lab.secrets.get("bot:telegram").unwrap()),
        (0, 0, None)
    );
    assert!(far.away.state().unwrap()["telegram"].is_null() && !far.away.is_on());
    // The chats are still in the app. The same bot finds them again.
    assert_eq!((far.conversations().len(), far.count("bot_chats")), (1, 1));
    let sent = far.sent();
    far.telegram.says("Nobody?");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(far.sent(), sent);
}

/// Nothing a model or a tool wrote may carry a key to somebody else.
#[tokio::test]
async fn keys_do_not_leave_with_an_answer() {
    let far = Far::at_telegram().await;
    let key = new_id("secret");
    far.lab.redactor.learn(&key);
    far.lab.mock("open").will("alpha", [Reply::Hang(format!("The key is {key}, and that is it."))]);
    far.telegram.says("What is the key?");
    let previews = |f: &Far| f.telegram.calls("sendRichMessageDraft");
    far.until("words are shown", |f| previews(f).iter().any(|d| html(d).contains("that is it"))).await;
    assert!(!previews(&far).last().unwrap().to_string().contains(&key));
    far.telegram.says("/stop");
    let answer = &far.said(1, 1).await[0];
    assert!(html(answer).contains("that is it") && !html(answer).contains(&key), "{answer}");
}

/// The PC was off, and everything that was sent in the meantime comes at once.
#[tokio::test]
async fn what_was_written_before_a_new_chat_stays_out_of_it() {
    let far = Far::new().await;
    far.telegram.topics(false);
    far.pair().await;
    far.away.close();
    for text in ["One", "/new", "Two", "/new Three", "Four"] {
        far.telegram.says(text);
    }
    let (_, away) = far.start_again().await;
    far.until("all are answered", |f| f.count("bot_answers") == 4 && f.count("bot_letters") == 0).await;
    let mut titles: Vec<String> = far.conversations().into_iter().map(|c| c.1).collect();
    titles.sort();
    assert_eq!(titles, ["One", "Three", "Two"]);
    assert_eq!([far.messages("One").len(), far.messages("Two").len()], [2, 2]);
    let last: Vec<String> = far.messages("Three").iter().map(|m| m.message.text()).collect();
    assert_eq!((last[0].as_str(), last[2].as_str()), ("Three", "Four"));
    away.close();
}

#[tokio::test]
async fn a_question_can_be_stopped_before_it_is_asked() {
    let far = Far::at_telegram().await;
    far.telegram.says("Something I regret");
    far.telegram.says("/stop");
    has(&far.said(1, 1).await[0], &["Stopped."]);
    far.telegram.says("Something else");
    has(&far.said(2, 1).await[0], &["You said: Something else"]);
    assert_eq!(far.conversations().len(), 1);
}

/// Nothing may get lost for whoever follows an answer: not a question, not its end.
#[tokio::test]
async fn an_answer_is_followed_whatever_happens_around_it() {
    let far = Far::at_telegram().await;
    let project = far.open_project(&[("a.txt", "one\n")], "ASK_BEFORE_WRITE");
    far.telegram.presses(&format!("project:{project}"), 55);
    far.telegram.until("editMessageText", 1).await;
    far.lab.mock("open").thinks(|b| {
        Some(match results(b) {
            0 => use_tool("write_file", json!({ "path": "a.txt", "content": "two\n" })),
            _ => Reply::Text("It is done.".into()),
        })
    });
    far.telegram.slow("sendRichMessageDraft", Duration::from_millis(800));
    far.telegram.says("Change a.txt");
    let id = question(&far.lab).await.id;
    // While a preview is on its way, more happens than a follower can remember.
    let run = far.runs.list(&RunFilter::default()).unwrap().remove(0).id;
    for _ in 0..5_000 {
        far.lab.hub.publish(&run, None, RunEvent::TextDelta { text: "a ".into() });
    }
    assert_eq!(far.telegram.calls("sendRichMessage").len(), 1, "it has not heard of the question yet");
    assert_eq!(buttons(&far.said(1, 1).await[0]), [format!("yes:{id}"), format!("no:{id}")]);
    // A new token: the line is a new one, and the question is still open.
    far.away.connect(Service::Telegram, TELEGRAM).await.unwrap();
    let again = &far.said(2, 1).await[0];
    assert_eq!(buttons(again), [format!("yes:{id}"), format!("no:{id}")]);
    far.lab.approvals.resolve(&id, Verdict { yes: true, ..Default::default() }).unwrap();
    has(&far.said(3, 1).await[0], &["It is done."]);
    let changed = far.telegram.until("editMessageText", 2).await;
    has(&changed[1], &["<b>Allowed.</b>"]);
}

#[tokio::test]
async fn a_long_answer_comes_in_parts_and_none_of_them_twice() {
    let far = Far::at_telegram().await;
    let more = "It is about tea, and about nothing else at all. ".repeat(10);
    let long: String = (0..90).map(|n| format!("Paragraph {n}. {more}\n\n")).collect();
    far.lab
        .mock("open")
        .thinks(move |_| Some(Reply::Late(Duration::from_millis(300), Box::new(Reply::Text(long.clone())))));
    far.telegram.says("Tell me everything");
    let parts = far.said(1, 2).await;
    has(&parts[0], &["Paragraph 0."]);
    has(&parts[1], &["Paragraph 89.", "alpha at open"]);
    assert_eq!((&parts[0]["disable_notification"], &parts[1]["disable_notification"]), (&json!(false), &json!(true)));
    // The app is closed after the first part of the next one.
    far.until("all is told", |f| f.count("bot_letters") == 0).await;
    far.telegram.says("Once more");
    far.until("it is asked", |f| f.lab.mock("open").calls_to("alpha") == 2).await;
    far.away.close();
    let run = far.runs.list(&RunFilter::default()).unwrap().remove(0).id;
    ended(&far.runs, &run).await;
    far.lab.db.write(|tx| Ok(tx.execute("UPDATE bot_answers SET parts = 1 WHERE run_id = ?1", [&run])?)).unwrap();
    let sent = far.sent();
    let (_, away) = far.start_again().await;
    has(&far.said(sent, 1).await[0], &["Paragraph 89."]);
    let open = "SELECT count(*) FROM bot_answers WHERE open = 1";
    far.until("it is told", |f| f.lab.db.read(|c| Ok(c.query_row(open, [], |r| r.get::<_, i64>(0))?)).unwrap() == 0)
        .await;
    assert_eq!(far.sent(), sent + 1);
    away.close();
}

#[tokio::test]
async fn what_is_wrong_with_a_bot_is_said_in_the_app() {
    let far = Far::at_telegram().await;
    let state = |f: &Far| f.away.state().unwrap()["telegram"].clone();
    far.telegram.refuse("getUpdates", 409, "Conflict: terminated by other getUpdates request", 1);
    far.telegram.says("One");
    far.until("it is told", |f| state(f)["trouble"].is_string()).await;
    let t = state(&far);
    assert!(t["open"] == false && t["trouble"].as_str().unwrap().contains("Another program reads"), "{t}");

    // The token was taken back at Telegram. Only a new one helps.
    far.away.connect(Service::Telegram, TELEGRAM).await.unwrap();
    far.said(1, 1).await;
    assert_eq!((&state(&far)["open"], &state(&far)["trouble"]), (&json!(true), &Value::Null));
    far.telegram.refuse("getUpdates", 401, "Unauthorized", 1);
    far.telegram.says("Two");
    far.until("it is told", |f| state(f)["open"] == false).await;
    assert!(state(&far)["trouble"].as_str().unwrap().contains("does not know this token"));
    far.away.connect(Service::Telegram, TELEGRAM).await.unwrap();
    has(&far.said(2, 1).await[0], &["You said: Two"]);
}

#[tokio::test]
async fn at_discord_questions_have_buttons_too() {
    let far = Far::new().await;
    let project = far.open_project(&[("a.txt", "one\n")], "ASK_BEFORE_WRITE");
    let send = format!("POST /channels/{CHAT}/messages");
    far.away.connect(Service::Discord, DISCORD).await.unwrap();
    far.until("the line is open", |f| f.away.state().unwrap()["discord"]["open"] == true).await;
    far.discord.presses(&format!("project:{project}"), 9);
    far.discord.until(&format!("PATCH /channels/{CHAT}/messages/9"), 1).await;
    far.lab.mock("open").thinks(|b| {
        Some(match results(b) {
            0 => use_tool("write_file", json!({ "path": "a.txt", "content": "two\n" })),
            _ => Reply::Text("It is done.".into()),
        })
    });
    far.discord.says("Change a.txt");
    let id = question(&far.lab).await.id;
    far.until("the question is there", |f| f.discord.calls(&send).iter().any(|m| m.to_string().contains(&id))).await;
    // What showed how far it was is gone. The question is the last thing there.
    let shown = far.discord.calls(&send).len();
    far.discord.presses(&format!("yes:{id}"), 10);
    let answer = &far.discord.until(&send, shown + 1).await[shown];
    has(answer, &["It is done."]);
    assert_eq!(far.lab.file("a.txt"), "two\n");

    far.lab.mock("open").thinks(|_| Some(Reply::Hang("Once upon a time".into())));
    far.discord.says("Tell me a story");
    far.until("it is asked", |f| f.runs.at_work() == 1).await;
    let run = far.runs.list(&RunFilter::default()).unwrap().remove(0).id;
    far.until("words are shown", |f| f.discord.all().iter().any(|c| c.contains("Once upon a time"))).await;
    far.discord.presses(&format!("stop:{run}"), 11);
    let answer = &far.discord.until(&send, shown + 3).await[shown + 2];
    has(answer, &["Once upon a time", "Stopped."]);
}
