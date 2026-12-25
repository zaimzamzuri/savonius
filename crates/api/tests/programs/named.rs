//! Conversations that a program gives a name, so that it only sends what is new.

use super::responses::{heard, pieces};
use super::*;

const NAME: &str = "X-Conversation-ID";
const EXPECTED: &str = "X-Expected-Revision";
const MODE: &str = "X-Conversation-Mode";

type Headers<'a> = &'a [(&'a str, &'a str)];

impl Desk {
    async fn with_headers(&self, path: &str, headers: Headers<'_>, body: Value) -> Response {
        let mut r = self.client.post(format!("{}{path}", self.address)).bearer_auth(&self.key).json(&body);
        for (name, value) in headers {
            r = r.header(*name, *value);
        }
        r.send().await.unwrap()
    }
    /// The next thing the user says there.
    async fn say(&self, headers: Headers<'_>, text: &str) -> Got {
        self.step(headers, json!([says("user", text)])).await
    }
    async fn step(&self, headers: Headers<'_>, messages: Value) -> Got {
        got(self.with_headers("/chat/completions", headers, json!({ "messages": messages })).await).await
    }
}

fn says(role: &str, text: &str) -> Value {
    json!({ "role": role, "content": text })
}
/// Which name and which number an answer gives the conversation.
fn place(got: &Got) -> (&str, &str) {
    let word = |name: &str| got.1.get(name).map_or("", |v| v.to_str().unwrap());
    (word("x-conversation-id"), word("x-conversation-revision"))
}
fn text(got: &Got) -> &str {
    got.2["choices"][0]["message"]["content"].as_str().unwrap_or_else(|| panic!("{}", got.2))
}
/// Answers with the number of questions it was told.
fn counts(body: &Value) -> Option<Reply> {
    let asked = body["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "user").count();
    Some(Reply::Text(format!("Answer {asked}.")))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_conversation_with_a_name_only_needs_what_is_new() {
    let mut h = House::new().await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0")])).await;
    mock.thinks(counts);
    let d = h.programs(json!({})).await;
    let tea: Headers = &[(NAME, "tea")];

    let first = d.step(tea, json!([says("system", "Be short."), says("user", "Hi")])).await;
    assert_eq!((first.0, place(&first), text(&first)), (200, ("tea", "1"), "Answer 1."), "{}", first.2);
    assert_eq!(place(&d.say(tea, "And then?").await), ("tea", "2"));
    assert_eq!(heard(&mock), ["system: Be short.", "user: Hi", "assistant: Answer 1.", "user: And then?"]);
    // New rules take the place of the old ones, and hold from then on.
    d.step(tea, json!([says("system", "Be long."), says("user", "More.")])).await;
    assert_eq!((heard(&mock).len(), heard(&mock)[0].as_str()), (6, "system: Be long."));
    d.say(tea, "Still?").await;
    assert_eq!((heard(&mock).len(), heard(&mock)[0].as_str()), (8, "system: Be long."), "{:?}", heard(&mock));

    // Without a name, or under another one, nothing is known of it.
    let loose = d.say(&[], "Hi").await;
    assert_eq!((place(&loose), heard(&mock)), (("", ""), vec!["user: Hi".to_string()]));
    assert_eq!(place(&d.say(&[(NAME, "coffee")], "Hi").await), ("coffee", "1"));
    assert_eq!(heard(&mock), ["user: Hi"]);
    let made = h.post("/keys", json!({ "name": "Other" })).await;
    let other =
        Desk { key: made["secret"].as_str().unwrap().into(), address: d.address.clone(), client: d.client.clone() };
    assert_eq!(
        place(&other.say(tea, "Hi").await),
        ("tea", "1"),
        "the same name of another key is another conversation"
    );
    assert_eq!(heard(&mock), ["user: Hi"]);

    // It is still there after a new start of the app, also for the other format.
    h.again(|_| {}).await;
    let body = json!({ "messages": hi(), "max_tokens": 100, "system": "Be kind." });
    let got = got(d.with_headers("/messages", tea, body).await).await;
    assert_eq!((got.0, place(&got)), (200, ("tea", "5")), "{}", got.2);
    assert_eq!((heard(&mock).len(), heard(&mock)[0].as_str()), (10, "system: Be kind."));

    // The third format has a way of its own, and does not go on from an answer of this one.
    let got = super::got(d.with_headers("/responses", tea, json!({ "input": "Hi" })).await).await;
    assert_eq!(wrong(&got), (400, "unsupported_feature", NAME, true), "{}", got.2);
    let id = first.2["id"].as_str().unwrap();
    let got = d.ask("/responses", json!({ "input": "Hi", "previous_response_id": id })).await;
    assert_eq!((wrong(&got).0, wrong(&got).1), (404, "conversation_not_found"));
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_goes_on_from_a_place_where_a_conversation_is_not() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0")])).await;
    mock.thinks(counts);
    let d = h.programs(json!({})).await;
    let tea: Headers = &[(NAME, "tea")];
    let at = |n: &'static str| [(NAME, "tea"), (EXPECTED, n)];

    let got = d.say(&at("1"), "Hi").await;
    assert_eq!(wrong(&got), (404, "conversation_not_found", NAME, true), "{}", got.2);
    assert_eq!(place(&d.say(&at("0"), "Hi").await), ("tea", "1"), "0 is for one that has not begun");
    assert_eq!(place(&d.say(&at("1"), "And then?").await), ("tea", "2"));
    for old in ["0", "1", "3"] {
        let got = d.say(&at(old), "And then?").await;
        assert_eq!(wrong(&got), (409, "conversation_conflict", EXPECTED, false), "{old}: {}", got.2);
    }

    // Whoever sends all of it has to say so, and it has to be the same.
    let all = |last: &str| {
        json!([
            says("user", "Hi"),
            says("assistant", last),
            says("user", "And then?"),
            says("assistant", "Answer 2."),
            says("user", "Last one.")
        ])
    };
    let got = d.step(tea, all("Answer 1.")).await;
    assert_eq!(wrong(&got), (409, "conversation_conflict", "messages", false), "{}", got.2);
    let full: Headers = &[(NAME, "tea"), (MODE, "full")];
    let got = d.step(full, all("Something else.")).await;
    assert_eq!(wrong(&got), (409, "conversation_conflict", "messages", false), "{}", got.2);
    for last in ["Or else?", "And then?"] {
        let short = json!([says("user", "Hi"), says("assistant", "Answer 1."), says("user", last)]);
        assert_eq!(wrong(&d.step(full, short).await).1, "conversation_conflict", "{last}: a part of it is missing");
    }
    let asked = mock.seen().len();
    let got = d.step(full, all(" Answer 1.\n")).await;
    assert_eq!((got.0, place(&got), text(&got)), (200, ("tea", "3"), "Answer 3."), "{}", got.2);
    assert_eq!((mock.seen().len(), heard(&mock).len()), (asked + 1, 5), "nothing is said twice");
    let whole = json!([all("Answer 1.").as_array().unwrap().as_slice(), &[says("assistant", "Answer 3.")]].concat());
    let got = d.step(full, whole).await;
    assert_eq!(wrong(&got), (400, "invalid_request", "messages", true), "nothing is new: {}", got.2);

    let long = "a".repeat(201);
    for (headers, field) in [
        (vec![(EXPECTED, "1")], NAME),
        (vec![(MODE, "full")], NAME),
        (vec![(NAME, "")], NAME),
        (vec![(NAME, long.as_str())], NAME),
        (vec![(NAME, "tea"), (EXPECTED, "-1")], EXPECTED),
        (vec![(NAME, "tea"), (EXPECTED, "last")], EXPECTED),
        (vec![(NAME, "tea"), (MODE, "most")], MODE),
    ] {
        let got = d.say(&headers, "Hi").await;
        assert_eq!(wrong(&got), (400, "invalid_request", field, true), "{headers:?}: {}", got.2);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn only_an_answer_that_ended_well_is_a_step() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0")])).await;
    h.set(json!({ "routing": { "max_wait_seconds": 0 } })).await;
    mock.thinks(counts);
    let d = h.programs(json!({})).await;
    let tea: Headers = &[(NAME, "tea")];
    let stream = |text: &str| json!({ "messages": [says("user", text)], "stream": true });

    // One after the other without a pause: whoever has the end of an answer can go on.
    for n in 1..=20 {
        let r = d.with_headers("/chat/completions", tea, stream("Hi")).await;
        assert_eq!(
            (r.status().as_u16(), r.headers()["x-conversation-revision"].to_str().unwrap()),
            (200, &*n.to_string())
        );
        assert!(r.text().await.unwrap().ends_with("data: [DONE]\n\n"));
    }

    // While one is being answered, the next one has to wait. It may simply ask again.
    mock.will("", [Reply::Hang("Wait".into())]);
    let mut r = d.with_headers("/chat/completions", tea, stream("Slowly.")).await;
    r.chunk().await.unwrap();
    let got = d.say(tea, "Quick!").await;
    assert_eq!(wrong(&got), (409, "conversation_conflict", NAME, true), "{}", got.2);
    assert_eq!(got.1["retry-after"], "1");
    assert_eq!(d.say(&[(NAME, "coffee")], "Quick!").await.0, 200, "another one does not have to wait");
    // Whoever hangs up has got no answer, and the conversation is free again.
    drop(r);
    let mut now = got;
    for _ in 0..40 {
        if now.0 == 200 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        now = d.say(tea, "Quick!").await;
    }
    assert_eq!((now.0, place(&now)), (200, ("tea", "21")), "{}", now.2);
    assert_eq!(heard(&mock).iter().filter(|m| m.contains("Slowly.") || m.contains("Wait")).count(), 0);

    mock.will("", [Reply::Cut("Half an".into())]);
    let r = d.with_headers("/chat/completions", tea, stream("More.")).await;
    let all = r.text().await.unwrap();
    assert!(all.contains("Half an") && all.contains("\"error\"") && !all.contains("[DONE]"), "{all}");
    let at = |n: &'static str| [(NAME, "tea"), (EXPECTED, n)];
    assert_eq!(d.say(&at("22"), "Hi").await.0, 409);
    assert_eq!(d.say(&at("21"), "Hi").await.0, 429, "still there, but its model takes a break after it broke off");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_conversation_that_is_deleted_in_the_middle_does_not_come_back_in_half() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0")])).await;
    mock.thinks(counts);
    let d = h.programs(json!({})).await;
    let tea: Headers = &[(NAME, "tea")];
    d.say(tea, "Hi").await;
    for stream in [false, true] {
        mock.will("", [Reply::Late(Duration::from_millis(400), Box::new(Reply::Text("Too late.".into())))]);
        let asked = mock.seen().len();
        let body = json!({ "messages": [says("user", "And then?")], "stream": stream });
        let (r, ()) = tokio::join!(d.with_headers("/chat/completions", tea, body), async {
            while mock.seen().len() == asked {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            h.post("/forget", json!({ "what": "conversations" })).await;
        });
        let (status, text) = (r.status().as_u16(), r.text().await.unwrap());
        assert_eq!(status, if stream { 200 } else { 409 }, "{text}");
        assert!(text.contains("conversation_conflict") && !text.contains("[DONE]"), "{text}");
        assert_eq!(place(&d.say(tea, "Hi").await), ("tea", "1"), "it begins anew");
        assert_eq!(heard(&mock), ["user: Hi"]);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_kept_is_compared_as_the_program_knows_it() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0")])).await;
    mock.thinks(counts);
    let d = h.programs(json!({})).await;
    let full: Headers = &[(NAME, "tea"), (MODE, "full")];

    // The app keeps this key, so it stands in no conversation.
    let secret = says("user", "My key is a-good-key-123.");
    let rules = says("system", "Never say a-good-key-123.");
    assert_eq!(d.step(full, json!([rules, secret])).await.0, 200);
    let got = d.step(full, json!([rules, secret, says("assistant", "Answer 1."), says("user", "And then?")])).await;
    assert_eq!((got.0, place(&got)), (200, ("tea", "2")), "{}", got.2);
    assert_eq!(heard(&mock).len(), 4);

    // A model that declines says nothing, and the program sends that back in its own way.
    let declined: Headers = &[(NAME, "no"), (MODE, "full")];
    mock.will("", [pieces(&[], "content_filter")]);
    let first = d.step(declined, json!([rules, says("user", "Hi")])).await;
    let said = first.2["choices"][0]["message"].clone();
    assert!(said["refusal"].is_string() && said["content"].is_null(), "{}", first.2);
    // It may also leave out the rules. Then there are none any more.
    let got = d.step(declined, json!([says("user", "Hi"), said, says("user", "Please?")])).await;
    assert_eq!((got.0, place(&got)), (200, ("no", "2")), "{}", got.2);
    assert_eq!(heard(&mock), ["user: Hi\n\nPlease?"]);
    d.say(&[(NAME, "no")], "Hm.").await;
    assert_eq!(heard(&mock), ["user: Hi\n\nPlease?", "assistant: Answer 1.", "user: Hm."]);
}

#[tokio::test(flavor = "multi_thread")]
async fn results_of_tools_are_enough_to_go_on() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model("glm-5.3", "0")])).await;
    mock.thinks(counts);
    let d = h.programs(json!({})).await;
    let tea: Headers = &[(NAME, "tea")];
    let call = |i: u32| json!({ "index": i, "id": format!("c{i}"), "type": "function", "function": { "name": "look", "arguments": format!("{{\"at\": {i}}}") } });
    let thinks = json!({ "reasoning_content": "Two places." });
    mock.will("", [pieces(&[thinks, json!({ "tool_calls": [call(0), call(1)] })], "tool_calls")]);
    let tools = json!([{ "type": "function", "function": { "name": "look", "parameters": { "type": "object" } } }]);
    let ask = async |messages: Value, headers: Headers<'_>| {
        got(d.with_headers("/chat/completions", headers, json!({ "messages": messages, "tools": tools })).await).await
    };

    let first = ask(hi(), tea).await;
    let said = first.2["choices"][0]["message"].clone();
    assert_eq!((said["tool_calls"].as_array().unwrap().len(), place(&first)), (2, ("tea", "1")), "{}", first.2);
    let seen = |i: u32| json!({ "role": "tool", "tool_call_id": format!("c{i}"), "content": "a tree" });
    let got = ask(json!([seen(0)]), tea).await;
    assert_eq!((wrong(&got).0, wrong(&got).2), (400, "messages"), "{}", got.2);
    assert!(got.2["error"]["message"].as_str().unwrap().contains("c1"), "{}", got.2);
    assert_eq!(ask(json!([said, seen(0), seen(1)]), tea).await.0, 409, "the calls are there already");

    // The program writes the arguments in its own way, and it is still the same call.
    let mut mine = said.clone();
    mine["tool_calls"][1]["function"]["arguments"] = "{\"at\":1}".into();
    let all = json!([says("user", "Hi"), mine, seen(0), seen(1)]);
    let got = ask(all, &[(NAME, "tea"), (MODE, "full")]).await;
    assert_eq!((got.0, place(&got)), (200, ("tea", "2")), "{}", got.2);
    assert_eq!(heard(&mock), ["user: Hi", "assistant: null", "tool: a tree", "tool: a tree"]);
    let sent = mock.seen().last().unwrap().body.clone();
    assert_eq!(sent["messages"][1]["reasoning_content"], "Two places.", "the same model gets its thoughts back");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_apps_own_work_goes_on_under_a_name_too() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0")])).await;
    mock.thinks(|_| Some(Reply::Text("It is heron.".into())));
    let root = h.folder.join("work");
    std::fs::create_dir_all(&root).unwrap();
    let project = h.post("/projects", json!({ "root": root, "permission_mode": "READ_ONLY" })).await;
    let d = h.programs(json!({ "project_id": project["id"] })).await;
    let tea: Headers = &[(NAME, "tea")];

    let got = d.step(tea, json!([says("system", "One sentence."), says("user", "What is the code word?")])).await;
    assert_eq!((got.0, text(&got), place(&got)), (200, "It is heron.", ("tea", "1")), "{}", got.2);
    let got = d.say(tea, "Say it again.").await;
    assert_eq!((got.0, place(&got)), (200, ("tea", "2")), "{}", got.2);
    let all = h.get("/conversations?archived=true").await;
    assert_eq!(all.as_array().unwrap().len(), 1, "{all}");
    let open = h.get(&format!("/conversations/{}", all[0]["id"].as_str().unwrap())).await;
    let mine: Vec<&str> = open["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["role"] == "user")
        .map(|m| m["parts"][0]["text"].as_str().unwrap())
        .collect();
    assert_eq!(mine, ["What is the code word?\n\nKeep to this:\nOne sentence.", "Say it again."]);
    d.step(tea, json!([says("system", "In capitals."), says("user", "Once more.")])).await;
    let run = h.get("/runs").await[0]["id"].as_str().unwrap().to_string();
    let asked = h.get(&format!("/runs/{run}")).await["run"]["objective"].clone();
    assert_eq!(asked, "Once more.\n\nKeep to this:\nIn capitals.");
    // It has no question for a team when only the past has one.
    let got = d.step(tea, json!([says("system", "Hurry.")])).await;
    assert_eq!((wrong(&got).0, wrong(&got).2), (400, "messages"), "{}", got.2);
}
