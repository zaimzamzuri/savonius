//! Planned jobs as the window sees them.

use super::*;

impl House {
    /// As if so much time had gone by since the plan was made.
    fn later(&self, id: &str, minutes: i64) {
        let sql = "UPDATE planned_jobs SET since = since - ?2 WHERE id = ?1";
        self.app.desk.db.write(|tx| Ok(tx.execute(sql, (id, minutes * 60_000))?)).unwrap();
    }
    async fn plans(&self) -> Vec<Value> {
        self.get("/planned").await["jobs"].as_array().unwrap().clone()
    }
    /// The run that the only plan has started, once there is one.
    async fn started(&self) -> Value {
        for _ in 0..750 {
            let last = self.plans().await[0]["last"].clone();
            if !last.is_null() {
                return last;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("it never starts");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_is_planned_starts_by_itself_and_can_be_read() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0")])).await;
    mock.thinks(|_| Some(Reply::Text("Nothing new.".into())));
    let every = json!({ "kind": "every", "minutes": 30 });
    let plan = json!({ "text": "Say what is new", "name": "News", "when": every, "requests": 5 });
    let made = h.post("/planned", plan).await;
    let id = made["id"].as_str().unwrap().to_string();
    assert_eq!((&made["is_on"], &made["look_only"], &made["requests"]), (&json!(true), &json!(true), &json!(5)));
    assert_eq!(made["next"].as_array().unwrap().len(), 3);
    assert!(h.app.planned.tick().unwrap() == 0 && h.plans().await[0]["last"].is_null());
    assert!(h.app.is_needed() && !h.app.is_reached(), "closing the window asks first");
    assert_eq!(h.get("/state").await["planned"], 1);

    h.later(&id, 31);
    h.app.planned.tick().unwrap();
    let last = h.started().await;
    h.ended(&last).await;
    let runs = h.get(&format!("/runs?planned={id}")).await;
    assert_eq!(runs.as_array().unwrap().len(), 1);
    let by = &runs[0]["options"]["planned"];
    assert_eq!((&runs[0]["status"], &by["why"], &by["name"]), (&json!("COMPLETED"), &json!("time"), &json!("News")));
    assert_eq!(runs[0]["options"]["requests"], 5);
    let chat = h.get(&format!("/conversations/{}", last["conversation_id"].as_str().unwrap())).await;
    assert!(chat["conversation"]["title"].as_str().unwrap().starts_with("News, "), "{chat}");
    // One that the user starts by hand is another one.
    let mine = h.post("/runs", json!({ "text": "Hello", "mode": "instant" })).await;
    h.ended(&mine).await;
    let now = h.post(&format!("/planned/{id}/run"), json!({})).await;
    h.ended(&now).await;
    assert_eq!(h.get(&format!("/runs?planned={id}")).await.as_array().unwrap().len(), 2);

    let off = json!({ "is_on": false, "when": { "kind": "week", "times": ["8:00"] } });
    let (status, changed) = h.call(Method::PATCH, &format!("/planned/{id}"), Some(off)).await;
    assert_eq!((status.as_u16(), &changed["next"], &changed["text"]), (200, &json!([]), &json!("Say what is new")));
    h.later(&id, 3 * 24 * 60);
    assert_eq!(h.app.planned.tick().unwrap(), 0);
    assert!(!h.app.is_needed() && h.get("/state").await["planned"] == 0);
    assert_eq!(h.call(Method::DELETE, &format!("/planned/{id}"), None).await.0, 204);
    assert!(h.plans().await.is_empty());
    assert_eq!(h.get("/runs").await.as_array().unwrap().len(), 3, "what it has done stays");
}

/// Nobody presses anything and nobody opens a page.
#[tokio::test(flavor = "multi_thread")]
async fn what_was_missed_starts_with_the_app() {
    let mut h = House::new().await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0")])).await;
    mock.thinks(|_| Some(Reply::Text("Nothing new.".into())));
    let plan = json!({ "text": "Say what is new", "when": { "kind": "every", "minutes": 600 } });
    let id = h.post("/planned", plan).await["id"].as_str().unwrap().to_string();
    h.later(&id, 610);
    h.again(|_| {}).await;
    let last = h.started().await;
    assert_eq!(last["options"]["planned"]["why"], "missed");
    h.ended(&last).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_next_times_are_shown_while_a_plan_is_made() {
    let h = House::new().await;
    let next = async |when: Value| h.post("/planned/next", json!({ "when": when })).await;
    let good = next(json!({ "kind": "month", "day": 31, "times": ["07:00", "19:00"] })).await;
    assert!(good["problem"].is_null() && good["next"].as_array().unwrap().len() == 3, "{good}");
    let bad = next(json!({ "kind": "week", "times": ["25:00"] })).await;
    assert!(bad["problem"].as_str().unwrap().contains("is no time") && bad["next"] == json!([]), "{bad}");
    let why =
        h.refused(Method::POST, "/planned", json!({ "text": "x", "when": { "kind": "every", "minutes": 0 } })).await;
    assert!(why.contains("Once a minute"), "{why}");
    let why = h.refused(Method::POST, "/planned", json!({ "text": "x", "when": { "kind": "files" } })).await;
    assert!(why.contains("Choose the project"), "{why}");
}
