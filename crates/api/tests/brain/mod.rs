//! The Brain as the window sees it.

use super::*;
use reqwest::header::CONTENT_DISPOSITION;

const NIGHT: i64 = 8 * 60 * 60 * 1_000;

impl House {
    /// As if everybody had been asleep since the last word. Then the app learns.
    async fn learns(&self) -> usize {
        let back = "UPDATE conversations SET updated_at = updated_at - ?1";
        self.app.desk.db.write(|tx| Ok(tx.execute(back, [NIGHT])?)).unwrap();
        self.app.desk.learn().await.unwrap()
    }
    async fn note(&self, body: Value) -> String {
        self.post("/notes", body).await["id"].as_str().unwrap().to_string()
    }
    async fn texts(&self, query: &str) -> Vec<String> {
        let page = self.get(&format!("/brain{query}")).await;
        page["notes"].as_array().unwrap().iter().map(|n| n["text"].as_str().unwrap().to_string()).collect()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_page_shows_and_changes_what_the_app_knows() {
    let h = House::new().await;
    let root = h.folder.join("shop");
    std::fs::create_dir_all(&root).unwrap();
    let project = h.post("/projects", json!({ "root": root })).await["id"].as_str().unwrap().to_string();
    let tea = h.note(json!({ "text": "Tea is green.", "kind": "fact" })).await;
    let tests = h.note(json!({ "text": "Tests come first.", "project_id": project, "pinned": true })).await;
    let money = h.note(json!({ "text": "The shop makes 3,000 a month.", "private": true })).await;
    assert!(!h.refused(Method::POST, "/notes", json!({ "text": " " })).await.is_empty());
    assert!(h.refused(Method::POST, "/notes", json!({ "text": "x".repeat(2_001) })).await.contains("2000 letters"));

    assert_eq!(h.texts("").await, ["Tests come first.", "The shop makes 3,000 a month.", "Tea is green."]);
    assert_eq!(h.texts("?project_id=").await.len(), 2, "what holds everywhere");
    assert_eq!(h.texts(&format!("?project_id={project}")).await, ["Tests come first."]);
    assert_eq!(h.texts("?private=true").await, ["The shop makes 3,000 a month."]);
    assert_eq!(h.texts("?words=gree").await, ["Tea is green."]);
    assert_eq!(h.texts("?limit=1&skip=2").await, ["Tea is green."]);
    let counts = h.get("/brain").await["counts"].clone();
    let of = |id: Value| counts.as_array().unwrap().iter().find(|c| c["project_id"] == id).unwrap().clone();
    assert_eq!(
        (&of(Value::Null)["notes"], &of(Value::Null)["private"], &of(json!(project))["notes"]),
        (&json!(2), &json!(1), &json!(1))
    );

    let off = json!({ "ids": [tea, money, "gone"], "change": { "state": "off" } });
    assert_eq!(h.post("/notes/many", off).await["changed"], 2);
    assert_eq!(h.texts("?state=off").await.len(), 2);
    let text = json!({ "ids": [tea], "change": { "text": "The same for all." } });
    assert!(!h.refused(Method::POST, "/notes/many", text).await.is_empty());
    let (status, changed) =
        h.call(Method::PATCH, &format!("/notes/{tea}"), Some(json!({ "text": "Tea is black.", "state": "on" }))).await;
    assert_eq!((status.as_u16(), &changed["text"], &changed["state"]), (200, &json!("Tea is black."), &json!("on")));
    assert_eq!(h.post("/notes/many", json!({ "ids": [money, tests], "remove": true })).await["changed"], 2);
    assert_eq!(h.call(Method::DELETE, &format!("/notes/{tea}"), None).await.0, 204);
    assert_eq!(h.texts("").await, [""; 0]);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_was_learned_stands_below_the_answer_and_can_be_forgotten() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0")])).await;
    let ask = async |text: &str, chat: Option<&Value>| {
        mock.will("gpt-oss-120b", [Reply::Text("Noted.".into())]);
        let run = h.post("/ask", json!({ "text": text, "mode": "instant", "conversation_id": chat })).await;
        assert_eq!(h.ended(&run).await["status"], "COMPLETED");
        run
    };
    let finds = |text: &str| {
        let notes = json!({ "notes": [{ "kind": "fact", "text": text, "about": "user", "replaces": 0 }] });
        mock.will("gpt-oss-120b", [Reply::Text(notes.to_string())]);
    };
    let run = ask("I run a small tea shop in Ipoh, and we ship on Tuesdays and Fridays only.", None).await;
    let chat = run["conversation_id"].clone();
    let page = format!("/conversations/{}", chat.as_str().unwrap());
    assert_eq!(h.get(&page).await["learned"], json!([]));
    finds("The user's tea shop in Ipoh ships on Tuesdays and Fridays only.");
    assert_eq!(h.learns().await, 1);
    let learned = h.get(&page).await["learned"][0].clone();
    assert_eq!(
        (&learned["run_id"], &learned["state"], &learned["source"]),
        (&run["id"], &json!("on"), &json!("learned")),
        "{learned}"
    );
    assert_eq!(h.get("/brain?source=learned").await["notes"][0]["talk"], h.get(&page).await["conversation"]["title"]);

    // The user wants to see every note first. Then it waits, and the window says so.
    h.set(json!({ "brain": { "ask": "all" } })).await;
    ask("By the way, my daughter is called Nur, and she helps in the shop on Saturdays.", Some(&chat)).await;
    finds("The user's daughter Nur helps in the shop on Saturdays.");
    assert_eq!(h.learns().await, 1);
    assert_eq!((h.get("/state").await["notes_waiting"].as_i64(), h.texts("?state=waiting").await.len()), (Some(1), 1));
    let id = h.get("/brain?state=waiting").await["notes"][0]["id"].as_str().unwrap().to_string();
    h.call(Method::PATCH, &format!("/notes/{id}"), Some(json!({ "state": "on" }))).await;
    assert_eq!(h.get("/state").await["notes_waiting"], 0);

    // What the user wrote themselves stays when the chat goes and takes along what was learned in it.
    h.note(json!({ "text": "Prices include tax." })).await;
    let wrong = json!({ "brain": { "learn": "always" } });
    assert!(!h.refused(Method::PATCH, "/settings", wrong).await.is_empty());
    assert_eq!(h.call(Method::DELETE, &format!("{page}?notes=true"), None).await.0, 204);
    assert_eq!(h.texts("").await, ["Prices include tax."]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chat_that_stays_at_home_says_so_and_can_be_let_out_again() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0")])).await;
    let made = h.post("/conversations", json!({ "at_home": true })).await;
    let page = format!("/conversations/{}", made["id"].as_str().unwrap());
    assert_eq!((&made["at_home"], &h.get(&page).await["conversation"]["at_home"]), (&json!(true), &json!(true)));
    let route = h.get("/models").await[0]["id"].clone();
    let ask =
        json!({ "text": "Hello", "mode": "instant", "conversation_id": made["id"], "options": { "route_id": route } });
    assert!(route.is_string(), "{route}");
    let why = h.refused(Method::POST, "/ask", ask.clone()).await;
    assert!(why.contains("your own PCs"), "{why}");
    let run = h.post("/ask", json!({ "text": "Hello", "mode": "instant", "conversation_id": made["id"] })).await;
    let ended = h.ended(&run).await;
    assert!(ended["status"] != "COMPLETED" && mock.calls_to("gpt-oss-120b") == 0, "{ended}");
    assert_eq!(h.call(Method::PATCH, &page, Some(json!({ "at_home": false }))).await.0, 200);
    mock.will("gpt-oss-120b", [Reply::Text("Hello!".into())]);
    let run = h.post("/ask", ask).await;
    assert_eq!(h.ended(&run).await["status"], "COMPLETED");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_notebook_goes_to_another_computer_as_a_file() {
    let (old, new) = (House::new().await, House::new().await);
    let root = old.folder.join("shop");
    std::fs::create_dir_all(&root).unwrap();
    let project = old.post("/projects", json!({ "root": root, "name": "Tea shop" })).await["id"].clone();
    old.note(json!({ "text": "The shop is in Ipoh." })).await;
    old.note(json!({ "text": "Tests come first.", "project_id": project })).await;
    old.note(json!({ "text": "The shop makes 3,000 a month.", "private": true })).await;

    let get = async |path: &str| {
        old.client.get(format!("{}/api{path}", old.address)).bearer_auth(&old.app.token).send().await.unwrap()
    };
    let sent = get("/brain/export").await;
    let name = sent.headers()[CONTENT_DISPOSITION].to_str().unwrap().to_string();
    assert!(name.contains("-brain-20") && name.contains(".json"), "{name}");
    let file = sent.text().await.unwrap();
    assert!(file.contains("The shop is in Ipoh.") && !file.contains("3,000"), "{file}");
    let file: Value = get("/brain/export?private=true").await.json().await.unwrap();

    let send = async |body: String| {
        let ask = new.client.post(format!("{}/api/brain/read", new.address)).bearer_auth(&new.app.token);
        ask.header("content-type", "application/json").body(body).send().await.unwrap()
    };
    let seen: Value = send(file.to_string()).await.json().await.unwrap();
    assert_eq!(
        (&seen["notes"], &seen["private"], &seen["sum"]["added"], &seen["sum"]["left_out"]),
        (&json!(3), &json!(1), &json!(2), &json!(1))
    );
    assert_eq!((&seen["projects"][0]["name"], &seen["projects"][0]["here"]), (&json!("Tea shop"), &Value::Null));
    assert_eq!(new.texts("").await, [""; 0], "to look at a file changes nothing");
    assert_eq!(send("a picture".into()).await.status(), 400);

    let places = json!({ seen["projects"][0]["id"].as_str().unwrap(): "" });
    let sum = new.post("/brain/import", json!({ "file": file, "mine": true, "places": places })).await;
    assert_eq!(sum, json!({ "added": 3, "renewed": 0, "same": 0, "left_out": 0 }));
    assert_eq!(new.texts("").await.len(), 3);
    let again = new.post("/brain/import", json!({ "file": file, "places": places })).await;
    assert_eq!((&again["added"], &again["same"]), (&json!(0), &json!(3)));
    assert!(
        new.refused(Method::POST, "/brain/import", json!({ "file": { "kind": "chat" } }))
            .await
            .contains("not a file of the Brain")
    );
}
