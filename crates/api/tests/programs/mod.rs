//! What the user's other programs can rely on: errors with a name, nothing left out quietly, and websites that only the
//! user can take a question to.

mod named;
mod once;
mod responses;

use super::*;
use reqwest::Response;
use reqwest::header::HeaderMap;

/// The address for other programs, with a key.
struct Desk {
    address: String,
    key: String,
    client: Client,
}

impl House {
    async fn programs(&self, scopes: Value) -> Desk {
        let (address, key) = self.public(scopes).await;
        Desk { address, key, client: self.client.clone() }
    }
}

fn hi() -> Value {
    json!([{ "role": "user", "content": "Hi" }])
}

/// The same request with more in it.
fn with(base: Value, more: Value) -> Value {
    let mut all = base;
    all.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    all
}

/// Status, headers and body.
type Got = (u16, HeaderMap, Value);

async fn got(r: Response) -> Got {
    let (status, headers) = (r.status().as_u16(), r.headers().clone());
    let text = r.text().await.unwrap();
    (status, headers, serde_json::from_str(&text).unwrap_or(Value::String(text)))
}

type Headers<'a> = &'a [(&'a str, &'a str)];

impl Desk {
    async fn send(&self, path: &str, body: &Value) -> Response {
        self.client.post(format!("{}{path}", self.address)).bearer_auth(&self.key).json(body).send().await.unwrap()
    }
    async fn with_headers(&self, path: &str, headers: Headers<'_>, body: Value) -> Response {
        let mut r = self.client.post(format!("{}{path}", self.address)).bearer_auth(&self.key).json(&body);
        for (name, value) in headers {
            r = r.header(*name, *value);
        }
        r.send().await.unwrap()
    }
    /// The same address with a key of another program.
    async fn other(&self, h: &House) -> Self {
        let made = h.post("/keys", json!({ "name": "Other" })).await;
        Self {
            key: made["secret"].as_str().unwrap().into(),
            address: self.address.clone(),
            client: self.client.clone(),
        }
    }
    async fn ask(&self, path: &str, body: Value) -> Got {
        got(self.send(path, &body).await).await
    }
    async fn chat(&self, more: Value) -> Got {
        self.ask("/chat/completions", with(json!({ "messages": hi() }), more)).await
    }
    async fn messages(&self, more: Value) -> Got {
        self.ask("/messages", with(json!({ "messages": hi(), "max_tokens": 100 }), more)).await
    }
    async fn list(&self, headers: &[(&str, &str)]) -> Value {
        let mut r = self.client.get(format!("{}/models", self.address)).bearer_auth(&self.key);
        for (name, value) in headers {
            r = r.header(*name, *value);
        }
        r.send().await.unwrap().json().await.unwrap()
    }
}

/// Status, code and field of an error, and whether a library may ask again by itself.
fn wrong(got: &Got) -> (u16, &str, &str, bool) {
    let e = &got.2["error"];
    assert!(!e["message"].as_str().unwrap_or_default().is_empty(), "{}", got.2);
    let word = |name: &str| e[name].as_str().unwrap_or("");
    (got.0, word("code"), word("param"), got.1.get("x-should-retry").is_none_or(|v| v != "false"))
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_that_a_program_asks_for_is_left_out_quietly() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0")])).await;
    mock.thinks(|_| Some(Reply::Text("Hello.".into())));
    let d = h.programs(json!({})).await;

    for (more, field) in [
        (json!({ "n": 2 }), "n"),
        (json!({ "logprobs": true }), "logprobs"),
        (json!({ "top_logprobs": 3 }), "top_logprobs"),
        (json!({ "logit_bias": { "50256": -100 } }), "logit_bias"),
        (json!({ "modalities": ["text", "audio"] }), "modalities"),
        (json!({ "audio": { "voice": "alloy", "format": "mp3" } }), "audio"),
        (json!({ "web_search_options": { "search_context_size": "low" } }), "web_search_options"),
        (json!({ "functions": [{ "name": "a" }] }), "functions"),
        (json!({ "tools": [{ "type": "web_search" }] }), "tools[0]"),
        (json!({ "tool_choice": { "type": "allowed_tools" } }), "tool_choice"),
        (json!({ "response_format": { "type": "grammar" } }), "response_format"),
        (json!({ "messages": [{ "role": "user", "content": [{ "type": "video_url" }] }] }), "messages[0]"),
    ] {
        let got = d.chat(more.clone()).await;
        assert_eq!(wrong(&got).0, 400, "{more}");
        assert_eq!((wrong(&got).1, wrong(&got).2), ("unsupported_feature", field), "{more}: {}", got.2);
        assert_eq!(got.2["error"]["type"], "invalid_request_error");
    }
    for (more, field) in [
        (json!({ "max_tokens": 50, "max_completion_tokens": 60 }), "max_tokens"),
        (json!({ "max_tokens": 0 }), "max_tokens"),
        (json!({ "temperature": "warm" }), "temperature"),
        (json!({ "stream": "yes" }), "stream"),
        (json!({ "stop": 7 }), "stop"),
        (json!({ "messages": [] }), "messages"),
        (
            json!({ "messages": [{ "role": "user", "content": "Hi" }, { "role": "wizard", "content": "Hi" }] }),
            "messages[1]",
        ),
    ] {
        let got = d.chat(more.clone()).await;
        assert_eq!((wrong(&got).0, wrong(&got).1, wrong(&got).2), (400, "invalid_request", field), "{more}: {}", got.2);
    }
    assert_eq!(mock.seen().len(), 0, "nothing of that went to a provider");

    // What stands for "as usual" asks for nothing, and what has no effect is named.
    let usual = json!({ "n": 1, "logprobs": false, "logit_bias": {}, "modalities": ["text"], "functions": null, "max_tokens": 50,
        "max_completion_tokens": 50, "store": false, "prompt_cache_key": "a", "user": "me", "presence_penalty": 0 });
    let got = d.chat(usual).await;
    assert_eq!((got.0, got.1.get("x-ignored-fields")), (200, None), "{}", got.2);
    let got = d.chat(json!({ "presence_penalty": 0.5, "verbosity": "low", "new thing\n": 1 })).await;
    assert_eq!((got.0, got.1["x-ignored-fields"].to_str().unwrap()), (200, "presence_penalty, verbosity"));
    let got = d.messages(json!({ "top_k": 5 })).await;
    assert_eq!((got.0, got.1["x-ignored-fields"].to_str().unwrap()), (200, "top_k"), "{}", got.2);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_error_says_whether_it_is_worth_asking_again() {
    let h = House::new().await;
    let mock = h
        .connect("groq", json!([model("gpt-oss-120b", "0"), model("gpt-oss-20b", "0"), model("gold-1", "0.00001")]))
        .await;
    h.set(json!({ "routing": { "max_wait_seconds": 0, "max_attempts": 1 } })).await;
    let d = h.programs(json!({})).await;

    assert_eq!(wrong(&d.chat(json!({ "model": "gold-1" })).await), (402, "paid_route_blocked", "model", true));
    assert_eq!(wrong(&d.chat(json!({ "model": "nothing" })).await), (404, "model_not_found", "model", true));

    // Many programs shorten a conversation only when they read these words.
    let long = json!({ "messages": [{ "role": "user", "content": "word ".repeat(200_000) }] });
    let got = d.chat(long.clone()).await;
    assert_eq!((wrong(&got).0, wrong(&got).1), (400, "context_length_exceeded"), "{}", got.2);
    assert!(got.2["error"]["message"].as_str().unwrap().starts_with("This exceeds the context window"), "{}", got.2);
    let got = d.messages(long).await;
    assert!(got.2["error"]["message"].as_str().unwrap().starts_with("prompt is too long"), "{}", got.2);
    assert_eq!((got.0, &got.2["error"]["type"]), (400, &json!("invalid_request_error")));
    assert_eq!(mock.seen().len(), 0);

    // A model that declines has answered. Asking again would not change that.
    let no = json!({ "choices": [{ "index": 0, "delta": {}, "finish_reason": "content_filter" }] });
    let declines = || Reply::sse(&format!("data: {no}\n\ndata: [DONE]\n\n"));
    mock.will("", [declines(), declines(), declines(), declines()]);
    let (status, _, body) = d.chat(json!({})).await;
    let first = &body["choices"][0];
    assert_eq!(
        (status, &first["finish_reason"], &first["message"]["content"]),
        (200, &json!("content_filter"), &Value::Null)
    );
    assert!(first["message"]["refusal"].as_str().unwrap().contains("declined"), "{body}");
    let r = d.send("/chat/completions", &json!({ "messages": hi(), "stream": true })).await;
    let pieces = events(r, |e| e == "[DONE]").await;
    assert_eq!(pieces.last().unwrap(), "[DONE]");
    assert!(pieces.iter().any(|p| p["choices"][0]["delta"]["refusal"].is_string()), "{pieces:?}");
    let (status, _, body) = d.messages(json!({})).await;
    assert_eq!((status, &body["stop_reason"], &body["content"]), (200, &json!("refusal"), &json!([])), "{body}");
    let r = d.send("/messages", &json!({ "messages": hi(), "max_tokens": 9, "stream": true })).await;
    let pieces = events(r, |e| e["type"] == "message_stop").await;
    let reason = pieces.iter().find(|p| p["type"] == "message_delta").unwrap()["delta"]["stop_reason"].clone();
    assert_eq!((reason, &pieces.last().unwrap()["type"]), (json!("refusal"), &json!("message_stop")));

    // An answer that broke off is not a whole one: no "[DONE]" after it. For a moment its model is left alone then.
    mock.will("gpt-oss-20b", [Reply::Cut("One two three four five six".into())]);
    let small = json!({ "model": "gpt-oss-20b", "messages": hi(), "stream": true });
    let pieces = events(d.send("/chat/completions", &small).await, |e| e == "[DONE]").await;
    let (last, told) = (pieces.last().unwrap(), (json!("provider_unavailable"), json!("api_error")));
    assert_eq!((&last["error"]["code"], &last["error"]["type"]), (&told.0, &told.1), "{pieces:?}");
    assert!(pieces.iter().any(|p| p["choices"][0]["delta"]["content"].as_str().is_some_and(|t| !t.is_empty())));
    let got = d.chat(json!({ "model": "gpt-oss-20b" })).await;
    assert_eq!(
        (wrong(&got), &got.2["error"]["type"]),
        ((429, "free_entitlement_unavailable", "", true), &json!("rate_limit_error"))
    );
    assert!(got.1["retry-after"].to_str().unwrap().parse::<u32>().unwrap() <= 5, "{:?}", got.1);

    // The account says no: that does not pass by itself, so no library may knock again and again.
    mock.thinks(|_| Some(Reply::error(402, "Insufficient credits")));
    let got = d.chat(json!({})).await;
    assert_eq!((wrong(&got).0, wrong(&got).3), (503, false), "{:?} {}", got.1, got.2);

    // The user has switched the provider off. Nothing is wrong with the request then.
    assert_eq!(h.call(Method::PATCH, "/providers/groq", Some(json!({ "enabled": false }))).await.0, 204);
    let got = d.chat(json!({})).await;
    assert_eq!((wrong(&got).0, wrong(&got).1, wrong(&got).3), (503, "no_eligible_provider", false), "{}", got.2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_wants_one_call_at_a_time_gets_one() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0")])).await;
    mock.thinks(|_| {
        Some(Reply::Tools(vec![("look".into(), "{\"at\":1}".into()), ("look".into(), "{\"at\":2}".into())]))
    });
    let d = h.programs(json!({})).await;
    let tool = json!([{ "type": "function", "function": { "name": "look", "parameters": { "type": "object" } } }]);
    let calls = async |more: Value| {
        let (_, _, body) = d.chat(with(json!({ "tools": tool }), more)).await;
        body["choices"][0]["message"]["tool_calls"].as_array().unwrap().len()
    };
    assert_eq!((calls(json!({})).await, calls(json!({ "parallel_tool_calls": false })).await), (2, 1));
    let r = d
        .send(
            "/chat/completions",
            &json!({ "messages": hi(), "tools": tool, "parallel_tool_calls": false, "stream": true }),
        )
        .await;
    let pieces = events(r, |e| e == "[DONE]").await;
    assert_eq!(pieces.iter().filter(|p| p["choices"][0]["delta"]["tool_calls"].is_array()).count(), 1, "{pieces:?}");
    let tool = json!([{ "name": "look", "input_schema": { "type": "object" } }]);
    let one = json!({ "type": "auto", "disable_parallel_tool_use": true });
    let (_, _, body) = d.messages(json!({ "tools": tool, "tool_choice": one })).await;
    assert_eq!(body["content"].as_array().unwrap().len(), 1, "{body}");
}

/// Most programs send the whole conversation with every request. The app keeps nothing of it, and nothing gets mixed up.
#[tokio::test(flavor = "multi_thread")]
async fn programs_that_send_everything_each_time_hear_nothing_of_each_other() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0")])).await;
    mock.thinks(|body| {
        let said = body["messages"].as_array().unwrap().iter().filter_map(|m| m["content"].as_str());
        let said = said.collect::<Vec<_>>().join("|");
        Some(Reply::Late(Duration::from_millis(30), Box::new(Reply::Text(format!("I heard: {said}")))))
    });
    let one = h.programs(json!({})).await;
    let two = one.other(&h).await;
    let ask = async |d: &Desk, word: &str| {
        let history = json!([{ "role": "user", "content": format!("{word} 1") }, { "role": "assistant", "content": format!("{word} 2") },
            { "role": "user", "content": format!("{word} 3") }]);
        let (_, _, body) = d.chat(json!({ "messages": history })).await;
        let heard = body["choices"][0]["message"]["content"].as_str().unwrap_or_else(|| panic!("{body}")).to_string();
        assert_eq!(heard, format!("I heard: {word} 1|{word} 2|{word} 3"));
    };
    for _ in 0..3 {
        tokio::join!(ask(&one, "tea"), ask(&one, "coffee"), ask(&two, "cocoa"), ask(&two, "milk"));
    }
    assert_eq!(mock.seen().len(), 12);
    let kept: Vec<Value> =
        h.get("/keys").await.as_array().unwrap().iter().map(|k| k["kept"]["answers"].clone()).collect();
    assert_eq!((kept, h.get("/conversations").await), (vec![json!(0), json!(0)], json!([])));
}

/// The allowance belongs to the account. No new conversation, no other key and no new chat in the app brings a new one.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_conversation_brings_no_new_allowance() {
    let h = House::new().await;
    let connect = async |id: &str, a_day: &str| {
        let mock = Mock::start(Duration::ZERO).await.unwrap();
        mock.stage().models = Some(json!({ "data": [model("gpt-oss-120b", "0")] }));
        mock.thinks(|_| Some(Reply::Text("Yes.".into())));
        let text = profile(id, &mock.base_url()).replace("limit = 100", a_day);
        h.post("/profiles", json!({ "text": text })).await;
        let key = json!({ "provider_id": id, "key": "a-good-key-123", "funded": false });
        assert_eq!(h.post("/providers/connect", key).await["account"]["status"], "WORKING");
        mock
    };
    let mock = connect("groq", "limit = 2").await;
    h.set(json!({ "routing": { "max_wait_seconds": 0 } })).await;
    let d = h.programs(json!({})).await;
    let other = d.other(&h).await;
    let ask = async |d: &Desk, name: Option<&str>| {
        let headers: Vec<(&str, &str)> = name.iter().map(|n| ("x-conversation-id", *n)).collect();
        got(d.with_headers("/chat/completions", &headers, json!({ "messages": hi() })).await).await
    };
    assert_eq!((ask(&d, Some("tea")).await.0, ask(&d, Some("tea")).await.0), (200, 200));
    for (who, name) in [(&d, Some("tea")), (&d, Some("coffee")), (&d, None), (&other, Some("tea")), (&other, None)] {
        let no = ask(who, name).await;
        assert_eq!((wrong(&no).0, wrong(&no).1), (429, "free_entitlement_unavailable"), "{name:?}: {}", no.2);
    }
    let run = h.post("/ask", json!({ "text": "Hi", "mode": "instant" })).await;
    let id = run["id"].as_str().unwrap();
    for _ in 0..500 {
        if h.get(&format!("/runs/{id}")).await["at_work"] == false {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(h.get(&format!("/runs/{id}")).await["run"]["status"], "WAITING_FOR_QUOTA");
    assert_eq!(mock.seen().len(), 2, "whoever has nothing left is not even asked");

    // Another account with an allowance of its own may answer.
    let second = connect("cerebras", "limit = 1").await;
    assert_eq!((ask(&d, Some("coffee")).await.0, ask(&d, Some("coffee")).await.0), (200, 429));
    assert_eq!((mock.seen().len(), second.seen().len()), (2, 1));
}

#[tokio::test(flavor = "multi_thread")]
async fn no_program_reaches_a_website() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0")])).await;
    let d = h.programs(json!({})).await;
    let names = |list: &Value| -> Vec<String> {
        let all = list["data"].as_array().unwrap().iter();
        all.filter_map(|m| m["id"].as_str().filter(|i| i.starts_with("web/")).map(str::to_string)).collect()
    };
    assert_eq!(names(&d.list(&[]).await), [""; 0], "a key without that right does not see them");

    let got = d.chat(json!({ "model": "web/chatgpt" })).await;
    assert_eq!(wrong(&got), (409, "intervention_required", "model", false));
    assert_eq!(got.2["error"]["type"], "invalid_request_error");
    assert!(got.2["error"]["message"].as_str().unwrap().contains("ChatGPT"), "{}", got.2);
    let got = d.messages(json!({ "model": "web/kimi" })).await;
    assert_eq!((got.0, &got.2["type"]), (409, &json!("error")), "{}", got.2);
    let none = d.chat(json!({ "model": "web/grok" })).await;
    assert_eq!((wrong(&none).0, wrong(&none).1), (404, "model_not_found"));
    assert!(
        none.2["error"]["message"].as_str().unwrap().contains("web/chatgpt, web/qwen, web/deepseek, web/kimi, web/glm")
    );
    let auto = d.chat(json!({ "model": "web/auto" })).await;
    assert_eq!(wrong(&auto), (503, "no_eligible_provider", "model", false), "nobody may choose one by itself");

    // A key can be allowed to hand in questions for them. It cannot be bound to one.
    let made = h.post("/keys", json!({ "name": "By hand", "scopes": { "by_hand": true } })).await;
    let may =
        Desk { key: made["secret"].as_str().unwrap().into(), address: d.address.clone(), client: d.client.clone() };
    h.set(json!({ "by_hand": { "off": ["glm"] } })).await;
    let list = may.list(&[]).await;
    assert_eq!(names(&list), ["web/chatgpt", "web/qwen", "web/deepseek", "web/kimi"]);
    let one = list["data"].as_array().unwrap().iter().find(|m| m["id"] == "web/qwen").unwrap();
    assert_eq!((&one["by_hand"], &one["owned_by"]), (&json!(true), &json!("by-hand")), "{one}");
    assert_eq!(names(&may.list(&[("anthropic-version", "2023-06-01")]).await).len(), 4);
    let off = may.chat(json!({ "model": "web/glm" })).await;
    assert_eq!((wrong(&off).0, wrong(&off).1), (403, "provider_disabled"));
    let bound = json!({ "name": "Bound", "scopes": { "model": "web/chatgpt" } });
    assert!(h.refused(Method::POST, "/keys", bound).await.contains("ChatGPT cannot be the model"));
    assert!(h.get("/by-hand").await["errands"].as_array().unwrap().is_empty() && mock.seen().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_watcher_learns_only_that_the_app_is_there() {
    let h = House::new().await;
    let d = h.programs(json!({})).await;
    let root = d.address.trim_end_matches("/v1").to_string();
    let look = async |path: &str, host: Option<&str>| {
        let mut r = h.client.get(format!("{root}{path}"));
        if let Some(host) = host {
            r = r.header("host", host);
        }
        let r = r.send().await.unwrap();
        (r.status().as_u16(), r.json::<Value>().await.unwrap())
    };
    assert_eq!(look("/health", None).await, (200, json!({ "status": "ok" })));
    assert_eq!(look("/ready", None).await, (200, json!({ "status": "ready", "simulated": true })), "practice says so");
    assert_eq!(look("/ready", Some("evil.example")).await.0, 403);
    assert_eq!(look("/health", Some("evil.example")).await.0, 403);

    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0")])).await;
    assert_eq!(look("/ready", None).await, (200, json!({ "status": "ready", "simulated": false })));
    // Nobody can be asked now. The reason stands in the app and not here.
    h.set(json!({ "routing": { "max_wait_seconds": 0 } })).await;
    mock.thinks(|_| Some(Reply::error(402, "Insufficient credits")));
    d.chat(json!({})).await;
    assert_eq!(look("/ready", None).await, (503, json!({ "status": "not_ready" })));
}
