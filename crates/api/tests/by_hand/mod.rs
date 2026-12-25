//! Questions that go to a chat website by hand, as the window sees them. The test plays the user.

use super::*;

impl House {
    /// Asks by hand, and waits until the text for the website is written.
    async fn carry(&self, body: Value) -> Value {
        let run = self.post("/ask", body).await;
        let run = self.ended(&run).await;
        assert_eq!(run["status"], "WAITING_FOR_ANSWER", "{run}");
        let open = self.get(&format!("/conversations/{}", run["conversation_id"].as_str().unwrap())).await;
        assert_eq!(open["errand"]["run_id"], run["id"], "{open}");
        open["errand"].clone()
    }
    async fn talk(&self, errand: &Value) -> Value {
        self.get(&format!("/conversations/{}", errand["conversation_id"].as_str().unwrap())).await
    }
}

fn to(errand: &Value, what: &str) -> String {
    format!("/errands/{}{what}", errand["id"].as_str().unwrap())
}

fn ask(text: &str) -> Value {
    json!({ "text": text, "options": { "route_id": "web:chatgpt" } })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_text_is_taken_to_a_website_and_its_answer_comes_back() {
    let h = House::new().await;
    let e = h.carry(ask("How tall is the tallest tree?")).await;
    assert_eq!(
        (&e["text"], &e["site"]["name"], &e["site"]["address"], &e["goes_on"]),
        (&json!("How tall is the tallest tree?"), &json!("ChatGPT"), &json!("https://chatgpt.com/"), &Value::Null)
    );
    assert_eq!((h.get("/state").await["by_hand"].clone(), h.get(&to(&e, "")).await), (json!(1), e.clone()));
    let page = h.get("/by-hand").await;
    assert_eq!(
        (page["errands"][0]["id"].clone(), page["errands"][0]["title"].clone()),
        (e["id"].clone(), e["title"].clone())
    );

    let answer = json!({ "text": "116 metres.", "address": "https://chatgpt.com/c/1", "model": "GPT-6" });
    let elsewhere = json!({ "text": "116 metres.", "address": "https://evil.example/c/1" });
    assert!(
        h.refused(Method::POST, &to(&e, "/answer"), elsewhere).await.contains("not the address of a chat at ChatGPT")
    );
    assert!(!h.refused(Method::POST, &to(&e, "/answer"), json!({ "text": "  " })).await.is_empty());
    let run = h.post(&to(&e, "/answer"), answer.clone()).await;
    assert_eq!((&run["id"], &run["status"]), (&e["run_id"], &json!("COMPLETED")));
    let talk = h.talk(&e).await;
    let last = &talk["messages"][1];
    assert_eq!(
        (&last["parts"][0]["text"], &last["route_id"], &last["route_label"]),
        (&json!("116 metres."), &json!("web:chatgpt"), &json!("ChatGPT (GPT-6), by hand"))
    );
    assert_eq!((&talk["errand"], &talk["web_chats"][0]["first_message_id"]), (&Value::Null, &last["id"]));
    assert_eq!(h.get("/state").await["by_hand"], 0);
    let page = h.get("/by-hand").await;
    let (site, past) = (&page["websites"][0], &page["past"][0]);
    assert_eq!((&site["chats"], &site["last"], &past["label"]), (&json!(1), past, &json!("ChatGPT (GPT-6), by hand")));
    assert!(past.get("text").is_none() && page["websites"][1]["last"].is_null(), "{page}");

    // A second click changes nothing, and another answer has no place any more.
    assert_eq!(h.post(&to(&e, "/answer"), answer).await["id"], run["id"]);
    let (status, body) = h.call(Method::POST, &to(&e, "/answer"), Some(json!({ "text": "93 metres." }))).await;
    assert_eq!((status.as_u16(), &body["error"]["kind"]), (409, &json!("conflict")), "{body}");
    assert_eq!(h.talk(&e).await["messages"].as_array().unwrap().len(), 2);

    // The chat there goes on, unless the user wants a new one.
    let mut more = ask("And the oldest?");
    more["conversation_id"] = e["conversation_id"].clone();
    let e = h.carry(more).await;
    let there = &e["goes_on"];
    assert_eq!((&there["number"], &there["address"]), (&json!(1), &json!("https://chatgpt.com/c/1")), "{e}");
    assert_eq!(e["text"], "And the oldest?");
    let run = h.post(&to(&e, "/fresh"), json!({})).await;
    assert_eq!(run["id"], e["run_id"]);
    h.ended(&run).await;
    let new = h.talk(&e).await["errand"].clone();
    assert!(new["id"] != e["id"] && new["goes_on"] == Value::Null, "{new}");
    assert!(new["text"].as_str().unwrap().contains("116 metres."), "{new}");
    assert_eq!(new["about"]["why"], "You wanted a new one.");
    assert!(new["about"].get("things").is_none(), "{new}");

    assert!(h.refused(Method::DELETE, "/by-hand/chatgpt/chats", json!({})).await.contains("still waits there"));
    h.post(&to(&new, "/answer"), json!({ "text": "4,800 years." })).await;
    let (status, forgotten) = h.call(Method::DELETE, "/by-hand/chatgpt/chats", None).await;
    assert_eq!((status.as_u16(), &forgotten["forgotten"]), (200, &json!(2)));
    assert_eq!(h.talk(&new).await["web_chats"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_text_can_be_put_away_or_given_to_a_model() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0")])).await;
    let e = h.carry(ask("How tall is the tallest tree?")).await;
    h.call(Method::POST, &format!("/runs/{}/cancel", e["run_id"].as_str().unwrap()), None).await;
    let talk = h.talk(&e).await;
    assert_eq!((&talk["errand"], &talk["runs"][0]["status"]), (&Value::Null, &json!("CANCELLED")));
    let (status, _) = h.call(Method::POST, &to(&e, "/answer"), Some(json!({ "text": "116 metres." }))).await;
    assert_eq!(status, 409);

    let mut more = ask("And the oldest?");
    more["conversation_id"] = e["conversation_id"].clone();
    let e = h.carry(more).await;
    mock.will("gpt-oss-120b", [Reply::Text("About 4,800 years.".into())]);
    let run = h.post(&format!("/runs/{}/model", e["run_id"].as_str().unwrap()), json!({ "route_id": null })).await;
    assert_eq!(h.ended(&run).await["status"], "COMPLETED");
    let talk = h.talk(&e).await;
    assert_eq!(talk["messages"].as_array().unwrap().last().unwrap()["parts"][0]["text"], "About 4,800 years.");
    assert_eq!(talk["errand"], Value::Null);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_known_about_each_website_is_shown() {
    let h = House::new().await;
    h.connect("groq", json!([model("gpt-oss-120b", "0"), model("gpt-oss-20b", "0.01")])).await;
    let page = h.get("/by-hand").await;
    let sites = page["websites"].as_array().unwrap();
    let names: Vec<&str> = sites.iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["ChatGPT", "Qwen", "DeepSeek", "Kimi", "GLM"]);
    assert_eq!((page["checked"].as_str().unwrap().len(), &page["errands"]), (10, &json!([])));
    for s in sites {
        assert!(["blocked", "unverified"].contains(&s["automatic"].as_str().unwrap()), "{s}");
        assert!(s["terms"].as_str().unwrap().starts_with("https://") && !s["why"].as_str().unwrap().is_empty(), "{s}");
        assert_eq!((&s["off"], &s["holds"]), (&json!(false), &s["usual_holds"]), "{s}");
    }
    // The way that its maker does offer to programs, as far as it costs nothing.
    let ways = sites[0]["ways"].as_array().unwrap();
    assert_eq!((ways.len(), &ways[0]["provider"], &sites[1]["ways"]), (1, &json!("groq"), &json!([])), "{ways:?}");

    h.set(json!({ "by_hand": { "off": ["chatgpt"], "holds": { "glm": 60000 } } })).await;
    let page = h.get("/by-hand").await;
    assert_eq!((&page["websites"][0]["off"], &page["websites"][4]["holds"]), (&json!(true), &json!(60000)));
    assert!(h.refused(Method::POST, "/ask", ask("Hello?")).await.contains("switched off"));
    assert!(h.get("/conversations").await.as_array().unwrap().is_empty(), "nothing is written down");
}
