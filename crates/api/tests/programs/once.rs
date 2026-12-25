//! Requests that come twice, because a program has lost its connection. Nothing is done a second time for them.

use super::*;
use std::time::Instant;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const NAME: &str = "Idempotency-Key";
const MODEL: &str = "groq/gpt-oss-120b";
const AGAIN: &str = "idempotent-replayed";

impl Desk {
    async fn once(&self, name: &str, path: &str, body: &Value) -> Got {
        got(self.with_headers(path, &[(NAME, name)], body.clone()).await).await
    }
}

/// Whether nothing was done for this answer, because it was there already.
fn again(got: &Got) -> bool {
    got.1.contains_key(AGAIN)
}

/// Answers with a number that nobody gets twice.
fn number(mock: &Mock) {
    let mut n = 0;
    mock.thinks(move |_| {
        n += 1;
        Some(Reply::Text(format!("Answer {n}.")))
    });
}

#[tokio::test(flavor = "multi_thread")]
async fn the_same_request_gets_the_same_answer() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0")])).await;
    number(&mock);
    let d = h.programs(json!({})).await;
    let (chat, message, respond) =
        (json!({ "messages": hi() }), json!({ "messages": hi(), "max_tokens": 100 }), json!({ "input": "Hi" }));
    let stream = |body: &Value| with(body.clone(), json!({ "stream": true }));

    for (i, (path, body)) in [
        ("/chat/completions", chat.clone()),
        ("/chat/completions", stream(&chat)),
        ("/messages", message.clone()),
        ("/messages", stream(&message)),
        ("/responses", respond.clone()),
        ("/responses", stream(&respond)),
    ]
    .iter()
    .enumerate()
    {
        let name = format!("request {i}");
        let first = d.once(&name, path, body).await;
        assert_eq!((first.0, again(&first)), (200, false), "{}", first.2);
        assert!(first.2.to_string().contains(&(i + 1).to_string()), "{}", first.2);
        for _ in 0..2 {
            let mut next = d.once(&name, path, body).await;
            assert!(next.1.remove(AGAIN).is_some_and(|v| v == "true"), "{path}");
            next.1.remove("date");
            let mut headers = first.1.clone();
            headers.remove("date");
            assert_eq!((next.0, next.1, &next.2), (200, headers, &first.2), "{path}");
        }
        assert_eq!(mock.seen().len(), i + 1);
    }

    // Under the same name, something else is a mistake. Nobody can know which of the two was meant.
    let place = [(NAME, "request 0"), ("X-Conversation-ID", "tea")];
    for (path, headers, body) in [
        ("/chat/completions", &place[..1], with(chat.clone(), json!({ "temperature": 0 }))),
        ("/chat/completions", &place[..], chat.clone()),
        ("/responses", &place[..1], chat.clone()),
    ] {
        let got = got(d.with_headers(path, headers, body).await).await;
        assert_eq!(wrong(&got), (409, "idempotency_conflict", NAME, false), "{}", got.2);
    }
    assert_eq!(mock.seen().len(), 6);
    // Without a name, or from somebody else, it is another request.
    assert!(
        !again(&d.chat(json!({})).await)
            && !again(&d.other(&h).await.once("request 0", "/chat/completions", &chat).await)
    );
    assert_eq!(mock.seen().len(), 8);
    for name in ["", &"a".repeat(256)] {
        let got = d.once(name, "/chat/completions", &chat).await;
        assert_eq!(wrong(&got), (400, "invalid_request", NAME, true), "{}", got.2);
    }

    // The user gives the key a project. What was asked before that belongs to no project.
    let root = h.folder.join("work");
    std::fs::create_dir_all(&root).unwrap();
    let project = h.post("/projects", json!({ "root": root, "permission_mode": "READ_ONLY" })).await;
    let keys = h.get("/keys").await;
    let mine = keys.as_array().unwrap().iter().find(|k| k["name"] != "Other").unwrap_or_else(|| panic!("{keys}"));
    let change = json!({ "name": mine["name"], "scopes": { "project_id": project["id"] } });
    let path = format!("/keys/{}", mine["id"].as_str().unwrap());
    let (status, answer) = h.call(Method::PATCH, &path, Some(change)).await;
    assert!(status.is_success(), "{answer}");
    assert_eq!(wrong(&d.once("request 0", "/chat/completions", &chat).await).1, "idempotency_conflict");
}

#[tokio::test(flavor = "multi_thread")]
async fn whoever_lost_the_connection_comes_back_for_the_answer() {
    let h = House::new().await;
    let mock = h.connect_at(Duration::from_millis(20), "groq", json!([model("gpt-oss-120b", "0")])).await;
    let words: Vec<String> = (0..40).map(|n| format!("word{n}")).collect();
    let answer = words.join(" ");
    mock.thinks(move |_| Some(Reply::Text(answer.clone())));
    let d = h.programs(json!({})).await;
    let (path, body) = ("/chat/completions", json!({ "messages": hi() }));

    let r = d.client.post(format!("{}{path}", d.address)).bearer_auth(&d.key).header(NAME, "whole").json(&body);
    assert!(r.timeout(Duration::from_millis(200)).send().await.unwrap_err().is_timeout());
    let back = Instant::now();
    let (one, other) = tokio::join!(d.once("whole", path, &body), d.once("whole", path, &body));
    assert!(again(&one) && again(&other) && one.2 == other.2 && back.elapsed() < Duration::from_secs(5));
    assert_eq!(one.2["choices"][0]["message"]["content"], words.join(" "));
    assert_eq!(mock.seen().len(), 1);

    let body = with(body, json!({ "stream": true }));
    let mut r = d.with_headers(path, &[(NAME, "stream")], body.clone()).await;
    let first = r.chunk().await.unwrap().unwrap();
    drop(r);
    // It gets everything from the beginning on, and then reads along.
    let mut r = d.with_headers(path, &[(NAME, "stream")], body.clone()).await;
    assert_eq!(r.headers()[AGAIN], "true");
    let mut all = r.chunk().await.unwrap().unwrap().to_vec();
    assert_eq!(mock.stage().running, 1, "the model has not finished yet");
    while let Some(piece) = r.chunk().await.unwrap() {
        all.extend_from_slice(&piece);
    }
    assert!(all.starts_with(&first));
    let all = String::from_utf8(all).unwrap();
    let events = all.lines().filter_map(|l| serde_json::from_str::<Value>(l.strip_prefix("data: ")?).ok());
    let said: String = events.filter_map(|e| Some(e["choices"][0]["delta"]["content"].as_str()?.to_string())).collect();
    assert_eq!((said, all.ends_with("data: [DONE]\n\n")), (words.join(" "), true));
    assert_eq!((d.once("stream", path, &body).await.2, mock.seen().len()), (Value::String(all), 2));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_that_failed_may_come_again() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0"), model("glm-5.3", "0")])).await;
    number(&mock);
    let d = h.programs(json!({})).await;
    let body = json!({ "messages": hi() });
    for (path, body, fault) in [
        ("/chat/completions", body.clone(), Reply::error(400, "Something is wrong with it")),
        ("/chat/completions", with(body, json!({ "stream": true })), Reply::Cut("Half".into())),
        ("/responses", json!({ "input": "Hi" }), Reply::error(400, "Something is wrong with it")),
        ("/responses", json!({ "input": "Hi", "stream": true }), Reply::Cut("Half".into())),
    ] {
        let name = format!("{path} {}", body["stream"]);
        mock.will("", [fault]);
        let first = d.once(&name, path, &body).await;
        assert!(
            first.2.to_string().contains("error") && !first.2.to_string().contains("Answer"),
            "{name}: {}",
            first.2
        );
        let second = d.once(&name, path, &body).await;
        assert_eq!((second.0, again(&second)), (200, false), "{name}: {}", second.2);
        assert!(second.2.to_string().contains("Answer"), "{name}: {}", second.2);
        let third = d.once(&name, path, &body).await;
        assert!(again(&third) && third.2 == second.2, "{name}: {}", third.2);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn work_of_the_app_is_begun_only_once() {
    let mut h = House::new().await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0"), model("glm-5.3", "0")])).await;
    let mut d = h.programs(json!({})).await;
    let long: String = (0..9_000).map(|n| format!("word{n} ")).collect();
    let long = long.trim().to_string();
    let runs = async |h: &House| h.get("/runs").await.as_array().unwrap().clone();

    for (n, stream) in [(1, false), (2, true)] {
        let (name, path) = (format!("team {n}"), "/chat/completions");
        let body = json!({ "model": "orchestrator/consensus", "messages": hi(), "stream": stream });
        // It fails. Asked again, also after a new start, the program hears the same, and nobody begins it once more.
        mock.thinks(|_| Some(Reply::error(400, "Something is wrong with it")));
        for start in [false, false, true] {
            if start {
                h.again(|_| {}).await;
                d.address = h.get("/state").await["api"]["address"].as_str().unwrap().into();
            }
            let asked = mock.seen().len();
            let got = d.once(&name, path, &body).await;
            assert!(got.2.to_string().contains("run_failed"), "{}", got.2);
            assert_eq!(runs(&h).await.len(), n, "{}", got.2);
            assert!(asked == 0 || start || n > 1 || mock.seen().len() >= asked);
        }
        let asked = mock.seen().len();
        d.once(&name, path, &body).await;
        assert_eq!(mock.seen().len(), asked, "no model was asked again");

        // The user lets it go on in the app. The program comes in the middle, and still gets every word.
        let answer = long.clone();
        mock.thinks(move |_| Some(Reply::Text(answer.clone())));
        let run = runs(&h).await[0]["id"].as_str().unwrap().to_string();
        let mut hub = h.app.desk.hub.watch(None);
        h.post(&format!("/runs/{run}/resume"), json!({})).await;
        loop {
            let item = tokio::time::timeout(Duration::from_secs(10), hub.next.recv()).await.unwrap().unwrap();
            let e = serde_json::to_value(&item.envelope).unwrap();
            if e["run_id"] == run.as_str() && e["task_id"].is_null() && e.to_string().contains("word5 ") {
                break;
            }
        }
        let text = |got: &Got| match stream {
            false => got.2["choices"][0]["message"]["content"].as_str().unwrap_or_default().to_string(),
            true => {
                let all = got.2.as_str().unwrap_or_default().lines();
                let events = all.filter_map(|l| serde_json::from_str::<Value>(l.strip_prefix("data: ")?).ok());
                events.filter_map(|e| Some(e["choices"][0]["delta"]["content"].as_str()?.to_string())).collect()
            }
        };
        let got = d.once(&name, path, &body).await;
        assert!(got.0 == 200 && again(&got) && text(&got) == long, "{:.300}", got.2.to_string());

        // Whatever happens to the app, it stays the same answer.
        h.again(|_| {}).await;
        d.address = h.get("/state").await["api"]["address"].as_str().unwrap().into();
        let (now, asked) = (Instant::now(), mock.seen().len());
        let got = d.once(&name, path, &body).await;
        assert!(got.0 == 200 && again(&got) && text(&got) == long, "{:.300}", got.2.to_string());
        assert!(now.elapsed() < Duration::from_secs(5), "it is there already");
        assert_eq!((runs(&h).await.len(), mock.seen().len()), (n, asked));
    }

    // The user deletes it. It was still done, so it is not done once more.
    let all = runs(&h).await;
    for run in &all {
        let (status, _) = h.call(Method::DELETE, &format!("/runs/{}", run["id"].as_str().unwrap()), None).await;
        assert!(status.is_success());
    }
    h.again(|_| {}).await;
    d.address = h.get("/state").await["api"]["address"].as_str().unwrap().into();
    let body = json!({ "model": "orchestrator/consensus", "messages": hi(), "stream": false });
    let got = d.once("team 1", "/chat/completions", &body).await;
    assert_eq!((wrong(&got).0, wrong(&got).1, wrong(&got).3), (503, "run_failed", false), "{}", got.2);
    assert!(got.2.to_string().contains("deleted") && runs(&h).await.is_empty(), "{}", got.2);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_kept_comes_again_after_a_new_start() {
    let mut h = House::new().await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0"), model("glm-5.3", "0")])).await;
    number(&mock);
    let mut d = h.programs(json!({})).await;
    let stream = |body: Value| with(body, json!({ "stream": true }));
    let requests = [
        ("a", "/chat/completions", Some("tea"), json!({ "messages": hi(), "model": MODEL, "verbosity": "low" })),
        ("b", "/chat/completions", Some("tea"), stream(json!({ "messages": hi(), "model": MODEL }))),
        ("c", "/messages", Some("milk"), json!({ "messages": hi(), "model": MODEL, "max_tokens": 100 })),
        ("d", "/messages", Some("milk"), stream(json!({ "messages": hi(), "model": MODEL, "max_tokens": 100 }))),
        ("e", "/responses", None, json!({ "input": "Hi", "model": MODEL, "user": "me" })),
        ("f", "/responses", None, stream(json!({ "input": "Hi", "model": MODEL }))),
        ("g", "/responses", None, json!({ "input": "Hi", "model": "orchestrator/consensus", "background": true })),
    ];
    let ask = async |d: &Desk, i: usize| {
        let (name, path, chat, body) = &requests[i];
        let headers: Vec<_> = [(NAME, *name)].into_iter().chain(chat.map(|c| ("X-Conversation-ID", c))).collect();
        got(d.with_headers(path, &headers, body.clone()).await).await
    };
    // How it begins, what it says, how it ends, and what its headers tell.
    let sense = |got: &Got| {
        let events = |text: &str| -> Vec<Value> {
            text.lines().filter_map(|l| serde_json::from_str(l.strip_prefix("data: ")?).ok()).collect()
        };
        let mut all = got.2.as_str().map_or(vec![got.2.clone()], events);
        let words = ["/choices/0/delta/content", "/delta/text", "/delta"];
        let text: String =
            all.iter().filter_map(|e| words.iter().find_map(|p| Some(e.pointer(p)?.as_str()?.to_string()))).collect();
        for e in &mut all {
            // There may be fewer pieces.
            e.as_object_mut().unwrap().remove("sequence_number");
        }
        let header = |name: &str| got.1.get(name).map(|v| v.to_str().unwrap().to_string());
        let headers = ["x-conversation-id", "x-conversation-revision", "x-ignored-fields", "x-route-model"].map(header);
        (all.first().cloned(), text, all.last().cloned(), headers)
    };
    let mut before = Vec::new();
    for i in 0..requests.len() {
        let got = ask(&d, i).await;
        assert_eq!((got.0, again(&got)), (200, false), "{}", got.2);
        before.push(sense(&got));
    }
    let steps: Vec<_> = before.iter().map(|b| b.3[1].as_deref().unwrap_or("-")).collect();
    assert_eq!(steps, ["1", "2", "1", "2", "-", "-", "-"]);
    // Nobody waits for the last one, and then it is there.
    let wait = async |d: &Desk| {
        for _ in 0..500 {
            let got = ask(d, 6).await;
            assert!(got.0 == 200 && again(&got), "{}", got.2);
            if got.2["status"] == "completed" {
                return sense(&got);
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("it never ends");
    };
    let (id, done) = (before[6].0.as_ref().unwrap()["id"].clone(), wait(&d).await);
    let now = done.0.as_ref().unwrap();
    assert!(now["id"] == id && now.to_string().contains("Answer"), "{now}");
    before[6] = done;

    let asked = mock.seen().len();
    h.again(|_| {}).await;
    d.address = h.get("/state").await["api"]["address"].as_str().unwrap().into();
    let same = async |d: &Desk, ignored: bool| {
        for (i, before) in before.iter().enumerate() {
            for _ in 0..2 {
                let (name, got, mut before) = (requests[i].0, ask(d, i).await, before.clone());
                assert!(got.0 == 200 && again(&got), "{name}: {}", got.2);
                before.3[2] = before.3[2].take().filter(|_| ignored);
                assert_eq!(sense(&got), before, "{name}");
            }
        }
    };
    assert_eq!([0, 4].map(|i| before[i].3[2].as_deref()), [Some("verbosity"), None]);
    same(&d, true).await;
    // Also when nobody could answer it any more.
    let all = h.get("/providers").await;
    let groq = all.as_array().unwrap().iter().find(|p| p["id"] == "groq").unwrap_or_else(|| panic!("{all}"));
    let account = groq["accounts"][0]["id"].as_str().unwrap_or_else(|| panic!("{groq}")).to_string();
    assert!(h.call(Method::DELETE, &format!("/accounts/{account}"), None).await.0.is_success());
    assert_eq!(wrong(&d.chat(json!({ "model": MODEL })).await).1, "model_not_found");
    same(&d, false).await;
    assert_eq!(mock.seen().len(), asked);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_deleted_does_not_come_again() {
    let mut h = House::new().await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0")])).await;
    number(&mock);
    let mut d = h.programs(json!({})).await;
    let hi = json!({ "input": "Hi" });
    for start in [false, true] {
        let first = d.once("a", "/responses", &hi).await;
        assert!(!again(&first), "{}", first.2);
        if start {
            h.again(|_| {}).await;
            d.address = h.get("/state").await["api"]["address"].as_str().unwrap().into();
        }
        assert!(again(&d.once("a", "/responses", &hi).await));
        // The program deletes it, and later on the user deletes everything.
        let path = format!("{}/responses/{}", d.address, first.2["id"].as_str().unwrap());
        assert_eq!(d.client.delete(path).bearer_auth(&d.key).send().await.unwrap().status(), 200);
        assert!(!again(&d.once("a", "/responses", &hi).await), "after a new start: {start}");
        assert!(again(&d.once("a", "/responses", &hi).await));
        h.post("/forget", json!({ "what": "conversations" })).await;
    }
    assert_eq!(mock.seen().len(), 4);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_that_is_too_large_is_refused_in_words() {
    let h = House::new().await;
    let d = h.programs(json!({})).await;
    let host = d.address.strip_prefix("http://").unwrap().split('/').next().unwrap();
    for (path, word) in [("chat/completions", "\"code\":\"request_too_large\""), ("messages", "\"type\":\"error\"")] {
        let mut line = tokio::net::TcpStream::connect(host).await.unwrap();
        // It only says how much it is going to send.
        let head = format!(
            "POST /v1/{path} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            d.key,
            64 * 1024 * 1024 + 1
        );
        line.write_all(head.as_bytes()).await.unwrap();
        let mut answer = vec![0; 4_000];
        let n = tokio::time::timeout(Duration::from_secs(5), line.read(&mut answer)).await.unwrap().unwrap();
        let answer = String::from_utf8_lossy(&answer[..n]);
        assert!(answer.starts_with("HTTP/1.1 413") && answer.contains(word) && answer.contains("64 MB"), "{answer}");
    }
}
