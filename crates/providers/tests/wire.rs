//! The adapters against a real server on this computer, speaking the real protocols.

use domain::caps::Modality;
use domain::chat::*;
use domain::clock::SystemClock;
use domain::error::{ErrorKind, ProviderError};
use domain::event::ProviderEvent as E;
use mock::{Mock, Reply};
use providers::{Call, Client, Endpoint, Profile, Timeouts};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

fn profile(mock: &Mock, protocol: &str, more: &str) -> Profile {
    let text = format!(
        r#"
        schema = 1
        id = "practice"
        name = "Practice"
        version = "2026-12-23"
        summary = "-"
        website = "http://127.0.0.1"
        protocol = "{protocol}"
        base_url = "{}"
        class = "RECURRING_FREE"
        simulated = true
        overage = {{ kind = "stops" }}
        pricing = {{ proof = "catalogue", url = "http://127.0.0.1", checked = "2026-12-23" }}
        tier = [{{ id = "free", label = "Free" }}]
        {more}
        "#,
        mock.base_url()
    );
    let with_list = if text.contains("[discovery]") {
        text
    } else {
        format!("{text}\n[discovery]\npath = \"/models\"\nprices = {{ at = \"/pricing\", unit = \"token\" }}")
    };
    Profile::parse(&with_list).unwrap()
}

fn client() -> Client {
    let short = Duration::from_millis(400);
    Client::new(
        "test/1",
        Timeouts { connect: short, first: Duration::from_millis(1500), idle: short, tail: Duration::from_millis(150) },
        Arc::new(SystemClock),
    )
    .unwrap()
}

struct Answer {
    events: Vec<E>,
    error: Option<ProviderError>,
}

impl Answer {
    fn text(&self) -> String {
        self.events.iter().filter_map(|e| if let E::Text(t) = e { Some(t.as_str()) } else { None }).collect()
    }
    fn thinking(&self) -> usize {
        self.events.iter().filter_map(|e| if let E::Thinking { chars } = e { Some(*chars) } else { None }).sum()
    }
    fn calls(&self) -> Vec<(String, String, String)> {
        let mut out: Vec<(String, String, String)> = Vec::new();
        for e in &self.events {
            match e {
                E::ToolStart { index, id, name } => {
                    assert_eq!(*index, out.len());
                    out.push((id.clone(), name.clone(), String::new()));
                }
                E::ToolArguments { index, delta } => out[*index].2.push_str(delta),
                _ => {}
            }
        }
        out
    }
    fn usage(&self) -> Usage {
        self.events.iter().find_map(|e| if let E::Usage(u) = e { Some(*u) } else { None }).unwrap_or_default()
    }
    fn finish(&self) -> Option<Finish> {
        self.events.iter().find_map(|e| if let E::Finish(f) = e { Some(*f) } else { None })
    }
    fn continuation(&self) -> Option<Value> {
        self.events.iter().find_map(|e| if let E::Continuation(v) = e { Some(v.clone()) } else { None })
    }
}

async fn ask(profile: &Profile, model: &str, request: &ChatRequest) -> Result<Answer, ProviderError> {
    let endpoint = Endpoint::of(profile);
    let call = Call { endpoint: &endpoint, key: Some("secret-key-123"), model, request, extra: &Value::Null };
    let mut stream = client().chat(&call).await?;
    let mut out = Answer { events: vec![], error: None };
    while let Some(event) = stream.next().await {
        match event {
            Ok(event) => out.events.push(event),
            Err(error) => out.error = Some(error),
        }
    }
    Ok(out)
}

fn hello() -> ChatRequest {
    ChatRequest { messages: vec![Message::system("Be brief."), Message::user("Hello")], ..Default::default() }
}

fn with_tools() -> ChatRequest {
    let spec = ToolSpec {
        name: "read_file".into(),
        description: "Reads".into(),
        parameters: json!({ "type": "object", "properties": { "path": { "type": "string" } } }),
    };
    ChatRequest { tools: vec![spec], ..hello() }
}

fn sse(chunks: &[Value]) -> Reply {
    let mut body: String = chunks.iter().map(|c| format!("data: {c}\n\n")).collect();
    body.push_str("data: [DONE]\n\n");
    Reply::sse(&body)
}

fn delta(delta: Value) -> Value {
    json!({ "choices": [{ "index": 0, "delta": delta }] })
}

fn end(reason: &str) -> Value {
    json!({ "choices": [{ "index": 0, "delta": {}, "finish_reason": reason }] })
}

async fn mock() -> Mock {
    Mock::start(Duration::ZERO).await.unwrap()
}

#[tokio::test]
async fn an_answer_arrives_in_pieces_with_its_token_count() {
    let m = mock().await;
    m.will("m", [Reply::Thinking { thought: "hm hm".into(), text: "Hello there, é😀!".into() }]);
    let p = profile(&m, "openai_chat", "");
    let request = ChatRequest {
        max_output_tokens: Some(50),
        temperature: Some(0.5),
        reasoning_effort: Some("low".into()),
        max_thinking: Some(25),
        ..hello()
    };
    let a = ask(&p, "m", &request).await.unwrap();
    assert_eq!((a.text(), a.thinking(), a.finish()), ("Hello there, é😀!".into(), 5, Some(Finish::Stop)));
    assert!(a.usage().is_known() && a.usage().reasoning_tokens == Some(2) && a.usage().cost_usd.is_none());
    assert!(a.continuation().is_none(), "thinking is only kept while tools are running");
    assert!(matches!(a.events[0], E::Accepted { .. }) && a.events[1] == E::Model("m".into()));
    let seen = &m.seen()[0];
    assert_eq!(seen.key.as_deref(), Some("secret-key-123"));
    assert_eq!(seen.headers["user-agent"], "test/1");
    assert_eq!(
        seen.body,
        json!({ "model": "m", "messages": [{ "role": "system", "content": "Be brief." }, { "role": "user", "content": "Hello" }], "stream": true,
            "stream_options": { "include_usage": true }, "max_tokens": 50, "reasoning_effort": "low", "temperature": 0.5 })
    );
}

#[tokio::test]
async fn tool_calls_are_put_together_whatever_the_providers_accent() {
    let m = mock().await;
    let p = profile(&m, "openai_chat", "");
    let call = |v: Value| delta(json!({ "tool_calls": [v] }));
    // Two at a time, in pieces.
    m.will(
        "a",
        [Reply::Tools(vec![
            ("read_file".into(), r#"{"path":"a long name.txt"}"#.into()),
            ("read_file".into(), "{}".into()),
        ])],
    );
    let a = ask(&p, "a", &with_tools()).await.unwrap();
    let calls = a.calls();
    assert_eq!((calls.len(), calls[0].2.as_str(), calls[1].2.as_str()), (2, r#"{"path":"a long name.txt"}"#, "{}"));
    assert_ne!(calls[0].0, calls[1].0);
    assert_eq!(a.finish(), Some(Finish::ToolCalls));
    // Every call has number 0 and only the id tells them apart; the reason says "stop".
    m.will(
        "b",
        [sse(&[
            call(json!({ "index": 0, "id": "x", "function": { "name": "one", "arguments": "{\"a\":" } })),
            call(json!({ "index": 0, "function": { "arguments": "1}" } })),
            call(json!({ "index": 0, "id": "y", "function": { "name": "two", "arguments": "{}" } })),
            end("stop"),
        ])],
    );
    let a = ask(&p, "b", &with_tools()).await.unwrap();
    assert_eq!(a.calls(), [("x".into(), "one".into(), "{\"a\":1}".into()), ("y".into(), "two".into(), "{}".into())]);
    assert_eq!(a.finish(), Some(Finish::ToolCalls));
    // No number, no id, arguments as JSON, the name repeated.
    m.will("c", [sse(&[
        call(json!({ "function": { "name": "one", "arguments": { "a": 1 } } })),
        delta(json!({ "tool_calls": [{ "id": "k", "function": { "name": "two" } }, { "id": "k", "function": { "name": "two", "arguments": "{}" } }] })),
    ])]);
    let a = ask(&p, "c", &with_tools()).await.unwrap();
    let calls = a.calls();
    assert_eq!(
        (calls[0].1.as_str(), calls[0].2.as_str(), calls[1].2.as_str(), calls.len()),
        ("one", "{\"a\":1}", "{}", 2)
    );
    assert!(calls[0].0.starts_with("call"));
}

#[tokio::test]
async fn thinking_goes_back_only_to_the_model_it_came_from() {
    let m = mock().await;
    let p = profile(&m, "openai_chat", "");
    let detail =
        |text: &str| delta(json!({ "reasoning_details": [{ "type": "reasoning.text", "index": 0, "text": text }] }));
    m.will(
        "a",
        [sse(&[
            detail("one "),
            detail("two"),
            delta(json!({ "tool_calls": [{ "index": 0, "id": "x", "function": { "name": "f", "arguments": "" } }] })),
            end("tool_calls"),
        ])],
    );
    let a = ask(&p, "a", &with_tools()).await.unwrap();
    let back = a.continuation().unwrap();
    assert_eq!(back, json!({ "reasoning_details": [{ "type": "reasoning.text", "index": 0, "text": "one two" }] }));
    let call = ToolCall { id: "x".into(), name: "f".into(), arguments: "".into() };
    let mut turn = Message::assistant("");
    turn.tool_calls.push(call.clone());
    turn.continuation = Some(Continuation { provider: "practice".into(), model: "a".into(), data: back.clone() });
    let request =
        ChatRequest { messages: vec![Message::user("u"), turn, Message::tool(&call, "result")], ..with_tools() };
    for model in ["a", "b"] {
        m.will(model, [Reply::Text("ok".into())]);
        ask(&p, model, &request).await.unwrap();
        let sent = m.seen().last().unwrap().body["messages"].clone();
        assert_eq!(sent[1].get("reasoning_details").is_some(), model == "a");
        assert_eq!(sent[1]["tool_calls"][0]["function"]["arguments"], "{}", "an empty text would not be JSON");
        assert_eq!((&sent[1]["content"], &sent[2]["tool_call_id"]), (&Value::Null, &json!("x")));
    }
}

#[tokio::test]
async fn errors_keep_their_meaning_and_lose_the_key() {
    let m = mock().await;
    let p = profile(&m, "openai_chat", "");
    m.will(
        "m",
        [
            Reply::error(401, "Incorrect API key provided: secret-key-123"),
            Reply::limited("Rate limit reached", 7),
            Reply::error(402, "Insufficient credits"),
            Reply::Raw {
                status: 302,
                headers: vec![("location".into(), "http://127.0.0.1:9/steal".into())],
                body: String::new(),
            },
            Reply::Raw { status: 202, headers: vec![], body: String::new() },
        ],
    );
    let mut kinds = Vec::new();
    for i in 0..5 {
        let e = ask(&p, "m", &hello()).await.err().unwrap();
        assert!(!e.message.contains("secret-key"), "{}", e.message);
        assert_eq!(e.retry_at.is_some(), i == 1);
        kinds.push(e.kind);
    }
    use ErrorKind::*;
    assert_eq!(kinds, [AuthenticationFailed, RateLimited, PaymentRequired, ProviderUnavailable, ProviderUnavailable]);
    // Nobody is listening there.
    let mut gone = p.clone();
    gone.base_url = "http://127.0.0.1:9/v1".into();
    let e = ask(&gone, "m", &hello()).await.err().unwrap();
    assert!(!e.reached, "a request that never left costs nothing");
}

#[tokio::test]
async fn trouble_in_the_middle_is_told_apart_from_an_end() {
    let m = mock().await;
    let p = profile(&m, "openai_chat", "");
    m.will("m", [
        Reply::Cut("half an answer that is".into()),
        Reply::Hang("half an answer that is".into()),
        sse(&[delta(json!({ "content": "half" })), json!({ "error": { "code": 429, "message": "Rate limit exceeded: free-models-per-day" }, "choices": [{ "delta": {}, "finish_reason": "error" }] })]),
        Reply::sse("data: {\"choices\":[{\"delta\":{\"content\":\"half\"}}]}\n\n"),
        Reply::sse(""),
        Reply::sse("data: upstream gave up\n\n"),
    ]);
    let mut out = Vec::new();
    for _ in 0..6 {
        let a = ask(&p, "m", &hello()).await.unwrap();
        assert_eq!(a.finish(), None);
        out.push((a.text().len() > 3, a.error.unwrap().kind));
    }
    use ErrorKind::*;
    assert_eq!(
        out,
        [
            (true, StreamInterrupted),
            (true, StreamInterrupted),
            (true, QuotaExhausted),
            (true, StreamInterrupted),
            (false, StreamInterrupted),
            (false, ProviderUnavailable)
        ]
    );
    // A slow first word is an outage too, but it says that the time ran out.
    m.will("m", [Reply::Late(Duration::from_secs(5), Box::new(Reply::Text("late".into())))]);
    assert_eq!(ask(&p, "m", &hello()).await.err().unwrap().kind, NetworkTimeout);
}

#[tokio::test]
async fn endings_without_the_usual_marks_still_count() {
    let m = mock().await;
    let p = profile(&m, "openai_chat", "");
    // The end mark without a reason; a reason without the end mark; no stream at all; thinking written into the answer.
    m.will("m", [
        sse(&[delta(json!({ "content": "whole" }))]),
        Reply::sse(&format!("data: {}\n\ndata: {}\n\n", delta(json!({ "content": "whole" })), end("length"))),
        Reply::Raw {
            status: 200,
            headers: vec![("content-type".into(), "application/json; charset=utf-8".into())],
            body: json!({ "model": "x", "choices": [{ "message": { "role": "assistant", "content": "whole" }, "finish_reason": "stop" }],
                "usage": { "prompt_tokens": 9, "completion_tokens": 3, "cost": 0.25, "prompt_tokens_details": { "cached_tokens": 4 } } }).to_string(),
        },
        sse(&[delta(json!({ "content": "<thi" })), delta(json!({ "content": "nk>hm</think>\n\n" })), delta(json!({ "content": "whole" })), end("eos")]),
    ]);
    let mut finishes = Vec::new();
    for i in 0..4 {
        let a = ask(&p, "m", &hello()).await.unwrap();
        assert!(a.error.is_none(), "{i}: {:?}", a.error);
        assert_eq!(a.text(), "whole", "{i}");
        if i == 2 {
            assert_eq!((a.usage().cost_usd, a.usage().cached_tokens), (Some(0.25), Some(4)));
        }
        finishes.push(a.finish().unwrap());
    }
    assert_eq!(finishes, [Finish::Unknown, Finish::Length, Finish::Stop, Finish::Stop]);
}

#[tokio::test]
async fn reads_allowances_and_alarms_from_headers() {
    let m = mock().await;
    let p = profile(
        &m,
        "openai_chat",
        r#"
        report = [{ metric = "requests", window = "day", limit = "x-ratelimit-limit-requests", remaining = "x-ratelimit-remaining-requests", reset = "x-ratelimit-reset-requests" }]
        alarm = [{ header = "x-balance", means = "The request was charged." }]
    "#,
    );
    m.stage().headers = vec![
        ("x-ratelimit-limit-requests".into(), "100".into()),
        ("x-ratelimit-remaining-requests".into(), "99".into()),
        ("x-ratelimit-reset-requests".into(), "14m24s".into()),
    ];
    let a = ask(&p, "m", &hello()).await.unwrap();
    let E::Accepted { report, alarm } = &a.events[0] else { panic!() };
    assert_eq!((report.items[0].limit, report.items[0].remaining, alarm), (Some(100.0), Some(99.0), &None));
    m.stage().headers = vec![("x-balance".into(), "12".into())];
    let a = ask(&p, "m", &hello()).await.unwrap();
    assert!(
        matches!(&a.events[0], E::Accepted { alarm: Some(a), .. } if a.why == "The request was charged." && !a.account)
    );
}

#[tokio::test]
async fn the_accents_of_a_provider_come_from_its_profile() {
    let m = mock().await;
    let p = profile(
        &m,
        "openai_chat",
        r#"
        [request]
        max_tokens_field = "max_completion_tokens"
        stream_usage = false
        reasoning_field = "reasoning.effort"
        thinking_limit_field = "reasoning.max_tokens"
        no_schema_with_tools = true
        body = { provider = { allow_fallbacks = false } }
        headers = { "x-title" = "Savonius" }
    "#,
    );
    let format = Some(ResponseFormat::Schema { name: "plan".into(), schema: json!({ "type": "object" }) });
    let request = ChatRequest {
        max_output_tokens: Some(9),
        reasoning_effort: Some("high".into()),
        max_thinking: Some(4),
        response_format: format,
        tool_choice: ToolChoice::Tool("read_file".into()),
        ..with_tools()
    };
    ask(&p, "m", &request).await.unwrap();
    let seen = m.seen()[0].clone();
    assert_eq!(
        (&seen.body["max_completion_tokens"], &seen.body["reasoning"], &seen.body["provider"]),
        (&json!(9), &json!({ "effort": "high", "max_tokens": 4 }), &json!({ "allow_fallbacks": false }))
    );
    assert!(
        seen.body.get("stream_options").is_none()
            && seen.body.get("max_tokens").is_none()
            && seen.body.get("response_format").is_none()
    );
    assert_eq!(
        (&seen.body["tool_choice"]["function"]["name"], &seen.headers["x-title"]),
        (&json!("read_file"), &reqwest::header::HeaderValue::from_static("Savonius"))
    );
}

#[tokio::test]
async fn the_model_list_is_read_without_the_key_when_it_is_public() {
    let m = mock().await;
    let list = r#"
        [discovery]
        path = "/models"
        prices = { at = "/pricing", unit = "token" }
        [discovery.fields]
        context = ["/context_length"]
        tools = [{ at = "/supported_parameters", has = "tools" }]
        input = ["/architecture/input_modalities"]
        [account]
        path = "/key"
        tier = [{ id = "free", when = { at = "/data/plan", is = "practice" } }]
        setting_off = [{ setting = "Overage", when = { at = "/data/overage", is = false } }]
        report = [{ metric = "requests", window = "day", remaining = "/data/left", limit = "/data/limit" }]
    "#;
    let p = profile(&m, "openai_chat", list);
    let entries = client().catalogue(&p, Some("secret-key-123")).await.unwrap();
    use domain::cost::PriceVerdict::*;
    assert_eq!(entries.iter().filter(|e| e.price.verdict() == Free).count(), 3);
    assert!(entries.iter().any(|e| matches!(e.price.verdict(), Costs(_)) && e.id == "practice/priced"));
    assert_eq!(
        (entries[1].caps.tools, entries[0].caps.tools, entries[1].caps.input.clone()),
        (Some(true), Some(false), vec![Modality::Text])
    );
    let state = client().account(&p, Some("k")).await.unwrap().unwrap();
    assert_eq!((state.tier.as_deref(), state.settings_off.len(), state.report.items.len()), (Some("free"), 0, 0));
    m.stage().account = Some(json!({ "data": { "plan": "other", "overage": false, "left": "41", "limit": 50 } }));
    let state = client().account(&p, Some("k")).await.unwrap().unwrap();
    assert_eq!(
        (state.tier, state.settings_off, state.report.items[0].remaining),
        (None, vec!["Overage".to_string()], Some(41.0))
    );
    assert_eq!(client().account(&p, Some("bad")).await.unwrap_err().kind, ErrorKind::AuthenticationFailed);
}

const GEMINI: &str = r#"auth = { kind = "header", name = "x-goog-api-key" }"#;

fn gemini_sse(chunks: &[Value]) -> Reply {
    Reply::sse(&chunks.iter().map(|c| format!("data: {c}\r\n\r\n")).collect::<String>())
}

#[tokio::test]
async fn google_answers_and_signs_its_tool_calls() {
    let m = mock().await;
    let p = profile(&m, "gemini", GEMINI);
    m.will("gemini-x", [gemini_sse(&[
        json!({ "candidates": [{ "content": { "role": "model", "parts": [{ "text": "mulling", "thought": true }, { "text": "I will look. " }] } }], "modelVersion": "gemini-x-001", "usageMetadata": { "promptTokenCount": 20 } }),
        json!({ "candidates": [{ "content": { "parts": [
            { "functionCall": { "name": "read_file", "args": { "path": "a" }, "id": "g1" }, "thoughtSignature": "SIG" }, { "functionCall": { "name": "read_file", "args": { "path": "b" } } }] }, "finishReason": "STOP" }],
            "usageMetadata": { "promptTokenCount": 20, "candidatesTokenCount": 10, "thoughtsTokenCount": 5, "cachedContentTokenCount": 8 } }),
    ])]);
    let a = ask(&p, "gemini-x", &with_tools()).await.unwrap();
    assert_eq!((a.text().as_str(), a.thinking(), a.finish()), ("I will look. ", 7, Some(Finish::ToolCalls)));
    let calls = a.calls();
    assert_eq!(
        (calls[0].0.as_str(), calls[0].2.as_str(), calls[1].2.as_str()),
        ("g1", r#"{"path":"a"}"#, r#"{"path":"b"}"#)
    );
    assert_eq!(
        (a.usage().input_tokens, a.usage().output_tokens, a.usage().cached_tokens),
        (Some(20), Some(15), Some(8))
    );
    let seen = m.seen()[0].clone();
    assert_eq!(
        (seen.path.as_str(), seen.key.as_deref()),
        ("/v1/models/gemini-x:streamGenerateContent", Some("secret-key-123"))
    );
    assert_eq!(seen.body["systemInstruction"], json!({ "parts": [{ "text": "Be brief." }] }));
    assert_eq!(seen.body["tools"][0]["functionDeclarations"][0]["parametersJsonSchema"]["type"], "object");

    // The results go back in one turn, with the signature; another model's calls get Google's own stand-in.
    let mut turn = Message::assistant("I will look.");
    turn.tool_calls =
        calls.iter().map(|c| ToolCall { id: c.0.clone(), name: c.1.clone(), arguments: c.2.clone() }).collect();
    turn.continuation =
        Some(Continuation { provider: "practice".into(), model: "gemini-x".into(), data: a.continuation().unwrap() });
    let results = turn.tool_calls.iter().map(|c| Message::tool(c, "text")).collect::<Vec<_>>();
    for (model, signature) in [("gemini-x", "SIG"), ("gemini-y", "skip_thought_signature_validator")] {
        m.will(model, [gemini_sse(&[json!({ "candidates": [{ "content": { "parts": [{ "text": "Done" }] }, "finishReason": "MAX_TOKENS" }] })])]);
        let messages = [vec![Message::user("u"), turn.clone()], results.clone()].concat();
        let a = ask(
            &p,
            model,
            &ChatRequest { messages, max_output_tokens: Some(5), reasoning_effort: Some("low".into()), ..with_tools() },
        )
        .await
        .unwrap();
        assert_eq!(a.finish(), Some(Finish::Length));
        let body = m.seen().last().unwrap().body.clone();
        let turns = body["contents"].as_array().unwrap();
        assert_eq!(turns.iter().map(|t| t["role"].as_str().unwrap()).collect::<Vec<_>>(), ["user", "model", "user"]);
        assert_eq!(
            (&turns[1]["parts"][1]["thoughtSignature"], turns[1]["parts"][2].get("thoughtSignature")),
            (&json!(signature), None)
        );
        assert_eq!(turns[2]["parts"].as_array().unwrap().len(), 2);
        assert_eq!(
            turns[2]["parts"][0]["functionResponse"],
            json!({ "name": "read_file", "response": { "result": "text" }, "id": "g1" })
        );
        assert_eq!(
            body["generationConfig"],
            json!({ "maxOutputTokens": 5, "thinkingConfig": { "thinkingLevel": "LOW" } })
        );
    }
}

#[tokio::test]
async fn googles_refusals_and_errors_are_understood() {
    let m = mock().await;
    let p = profile(&m, "gemini", GEMINI);
    m.will(
        "g",
        [
            gemini_sse(&[json!({ "promptFeedback": { "blockReason": "SAFETY" } })]),
            gemini_sse(&[
                json!({ "candidates": [{ "finishReason": "MALFORMED_FUNCTION_CALL", "finishMessage": "bad" }] }),
            ]),
            gemini_sse(&[json!({ "candidates": [{ "content": { "parts": [{ "text": "half" }] } }] })]),
        ],
    );
    let mut kinds = Vec::new();
    for _ in 0..3 {
        kinds.push(ask(&p, "g", &hello()).await.unwrap().error.unwrap().kind);
    }
    assert_eq!(kinds, [ErrorKind::Refused, ErrorKind::InvalidToolCall, ErrorKind::StreamInterrupted]);
    m.will("g", [Reply::Raw { status: 429, headers: vec![], body: json!([{ "error": { "code": 429, "status": "RESOURCE_EXHAUSTED", "message": "Quota",
        "details": [{ "violations": [{ "quotaId": "GenerateRequestsPerDayPerProjectPerModel-FreeTier" }] }, { "retryDelay": "20s" }] } }]).to_string() }]);
    let e = ask(&p, "g", &hello()).await.err().unwrap();
    assert!(e.kind == ErrorKind::QuotaExhausted && e.retry_at.is_some());
}

const ANTHROPIC: &str = r#"auth = { kind = "header", name = "x-api-key" }"#;

fn named(events: &[Value]) -> Reply {
    Reply::sse(
        &events.iter().map(|e| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap())).collect::<String>(),
    )
}

fn block(at: u64, start: Value, deltas: &[Value]) -> Vec<Value> {
    let mut out = vec![json!({ "type": "content_block_start", "index": at, "content_block": start })];
    out.extend(deltas.iter().map(|d| json!({ "type": "content_block_delta", "index": at, "delta": d })));
    out.push(json!({ "type": "content_block_stop", "index": at }));
    out
}

fn message_start() -> Value {
    json!({ "type": "message_start", "message": { "id": "msg_1", "type": "message", "role": "assistant", "content": [], "model": "c-1", "stop_reason": null,
        "usage": { "input_tokens": 5, "cache_creation_input_tokens": 10, "cache_read_input_tokens": 20, "output_tokens": 1 } } })
}

#[tokio::test]
async fn anthropics_format_is_spoken_and_understood() {
    let m = mock().await;
    let p = profile(&m, "anthropic_messages", ANTHROPIC);
    let thinks = [
        json!({ "type": "thinking_delta", "thinking": "hm " }),
        json!({ "type": "thinking_delta", "thinking": "hm" }),
        json!({ "type": "signature_delta", "signature": "SIG" }),
    ];
    let writes = ["", "{\"path\":", "\"a\"}"].map(|piece| json!({ "type": "input_json_delta", "partial_json": piece }));
    let tool = |id: &str| json!({ "type": "tool_use", "id": id, "name": "read_file", "input": {} });
    let events = [
        vec![message_start(), json!({ "type": "ping" })],
        block(0, json!({ "type": "thinking", "thinking": "", "signature": "" }), &thinks),
        block(1, json!({ "type": "redacted_thinking", "data": "XYZ" }), &[]),
        block(2, json!({ "type": "text", "text": "" }), &[json!({ "type": "text_delta", "text": "I will look." })]),
        block(3, tool("toolu_1"), &writes),
        block(4, tool("toolu_2"), &[]),
        vec![
            json!({ "type": "something_new", "index": 9 }),
            json!({ "type": "message_delta", "delta": { "stop_reason": "tool_use", "stop_sequence": null }, "usage": { "output_tokens": 89 } }),
            json!({ "type": "message_stop" }),
        ],
    ]
    .concat();
    m.will("c", [named(&events)]);
    let request = ChatRequest {
        max_output_tokens: Some(50),
        temperature: Some(0.5),
        reasoning_effort: Some("minimal".into()),
        stop: vec!["END".into()],
        ..with_tools()
    };
    let a = ask(&p, "c", &request).await.unwrap();
    assert_eq!((a.text().as_str(), a.thinking(), a.finish()), ("I will look.", 5, Some(Finish::ToolCalls)));
    let call = |id: &str, arguments: &str| (id.to_string(), "read_file".to_string(), arguments.to_string());
    assert_eq!(a.calls(), [call("toolu_1", "{\"path\":\"a\"}"), call("toolu_2", "{}")]);
    let usage = a.usage();
    assert_eq!((usage.input_tokens, usage.output_tokens, usage.cached_tokens), (Some(35), Some(89), Some(20)));
    assert!(a.events.contains(&E::Model("c-1".into())));
    let seen = m.seen()[0].clone();
    assert_eq!((seen.path.as_str(), seen.key.as_deref()), ("/v1/messages", Some("secret-key-123")));
    assert!(seen.headers.get("authorization").is_none() && seen.headers["anthropic-version"] == "2023-06-01");
    assert_eq!(
        seen.body,
        json!({ "model": "c", "max_tokens": 50, "system": "Be brief.", "messages": [{ "role": "user", "content": [{ "type": "text", "text": "Hello" }] }], "stream": true,
            "tools": [{ "name": "read_file", "description": "Reads", "input_schema": { "type": "object", "properties": { "path": { "type": "string" } } } }],
            "output_config": { "effort": "low" }, "stop_sequences": ["END"] }),
        "without the temperature, which the newest version of the format refuses"
    );

    // Everything goes back in one turn, the thoughts first and unchanged, and only to the model that had them.
    let mut turn = Message::assistant("I will look.");
    turn.tool_calls = [("functions.read_file:0", "{\"path\":\"a\"}"), ("toolu_2", "")]
        .map(|(id, arguments)| ToolCall { id: id.into(), name: "read_file".into(), arguments: arguments.into() })
        .to_vec();
    turn.continuation =
        Some(Continuation { provider: "practice".into(), model: "c".into(), data: a.continuation().unwrap() });
    let picture = Part::Image { mime: "image/png".into(), data: "AAAA".into() };
    let mut results: Vec<Message> = turn.tool_calls.iter().map(|c| Message::tool(c, "text")).collect();
    results[1].parts.push(picture);
    let messages = [vec![Message::user("u"), turn], results, vec![Message::user("And now?")]].concat();
    for (model, thoughts) in [("c", 2), ("d", 0)] {
        m.will(model, [Reply::Text("Done".into())]);
        let request = ChatRequest { messages: messages.clone(), tool_choice: ToolChoice::Required, ..with_tools() };
        let a = ask(&p, model, &request).await.unwrap();
        assert_eq!((a.text().as_str(), a.finish(), a.continuation()), ("Done", Some(Finish::Stop), None));
        let body = m.seen().last().unwrap().body.clone();
        assert_eq!(body["tool_choice"], json!({ "type": "any" }));
        let turns = body["messages"].as_array().unwrap();
        assert_eq!(
            turns.iter().map(|t| t["role"].as_str().unwrap()).collect::<Vec<_>>(),
            ["user", "assistant", "user"]
        );
        let said = turns[1]["content"].as_array().unwrap();
        assert_eq!(said.len(), 3 + thoughts);
        if thoughts > 0 {
            assert_eq!(said[0], json!({ "type": "thinking", "thinking": "hm hm", "signature": "SIG" }));
            assert_eq!(said[1], json!({ "type": "redacted_thinking", "data": "XYZ" }));
        }
        let call = &said[thoughts + 1];
        assert_eq!((&call["id"], &call["input"]), (&json!("functions_read_file_0"), &json!({ "path": "a" })));
        let back = turns[2]["content"].as_array().unwrap();
        assert_eq!(
            back[0],
            json!({ "type": "tool_result", "tool_use_id": "functions_read_file_0", "content": "text" })
        );
        assert_eq!(
            back[1]["content"][1]["source"],
            json!({ "type": "base64", "media_type": "image/png", "data": "AAAA" })
        );
        assert_eq!((back.len(), &back[2]["text"]), (3, &json!("And now?")));
    }
}

#[tokio::test]
async fn anthropics_errors_and_whole_replies_are_understood() {
    let m = mock().await;
    let p = profile(&m, "anthropic_messages", ANTHROPIC);
    let error = |kind: &str| json!({ "type": "error", "error": { "type": kind, "message": "Not now" } });
    let half = block(0, json!({ "type": "text", "text": "" }), &[json!({ "type": "text_delta", "text": "half" })]);
    m.will(
        "c",
        [
            named(&[message_start(), error("overloaded_error")]),
            named(&[message_start(), error("rate_limit_error")]),
            named(&[error("billing_error")]),
            named(&[
                message_start(),
                json!({ "type": "message_delta", "delta": { "stop_reason": "schema_enforcement_failed" } }),
            ]),
            named(&[vec![message_start()], half].concat()),
        ],
    );
    let mut kinds = Vec::new();
    for _ in 0..5 {
        let a = ask(&p, "c", &hello()).await.unwrap();
        // The first number for the answer is only a stand-in, so it is not taken for what was used.
        assert_eq!(a.usage().output_tokens, None);
        kinds.push(a.error.unwrap().kind);
    }
    assert_eq!(
        kinds,
        [
            ErrorKind::ProviderUnavailable,
            ErrorKind::RateLimited,
            ErrorKind::PaymentRequired,
            ErrorKind::InvalidToolCall,
            ErrorKind::StreamInterrupted
        ]
    );
    let whole = json!({ "id": "msg_1", "type": "message", "role": "assistant", "model": "c", "content": [
        { "type": "text", "text": "Hi" }, { "type": "tool_use", "id": "t", "name": "read_file", "input": { "path": "b" } }],
        "stop_reason": "max_tokens", "usage": { "input_tokens": 7, "output_tokens": 3 } });
    let json = vec![("content-type".to_string(), "application/json".to_string())];
    m.will("c", [Reply::Raw { status: 200, headers: json.clone(), body: whole.to_string() }]);
    let a = ask(&p, "c", &hello()).await.unwrap();
    assert_eq!(
        (a.text().as_str(), a.calls()[0].2.as_str(), a.finish()),
        ("Hi", "{\"path\":\"b\"}", Some(Finish::Length))
    );
    assert_eq!((a.usage().input_tokens, a.usage().output_tokens), (Some(7), Some(3)));
    let refusal = json!({ "type": "error", "error": { "type": "invalid_request_error", "message": "Your credit balance is too low to access the API." } });
    m.will("c", [Reply::Raw { status: 400, headers: json, body: refusal.to_string() }]);
    assert_eq!(ask(&p, "c", &hello()).await.err().unwrap().kind, ErrorKind::PaymentRequired);
}

#[tokio::test]
async fn a_service_is_found_by_its_address_alone() {
    use providers::own::{Money, Service, Way};
    use providers::profile::{Auth, Protocol};
    let m = mock().await;
    let find = async |s: &Service, key: Option<&str>| s.find(&client(), key, "2026-12-25").await;
    let mut s = Service { address: m.addr.to_string(), money: Money::OwnComputer, ..Default::default() };
    let way = find(&s, None).await.unwrap();
    assert_eq!(way, Way { base_url: m.base_url(), format: Protocol::OpenaiChat, auth: Auth::None });
    m.stage().models = Some(
        json!({ "data": [{ "type": "model", "id": "c", "display_name": "C", "max_input_tokens": 9000 }], "has_more": false }),
    );
    let way = find(&s, Some("k")).await.unwrap();
    assert_eq!((way.format, way.auth.clone()), (Protocol::AnthropicMessages, Auth::Bearer));
    let models = client().catalogue(&s.profile("own-x", &way, "2026-12-25").unwrap(), Some("k")).await.unwrap();
    assert_eq!((models[0].name.as_str(), models[0].caps.context_window), ("C", Some(9000)));
    // No list there: the names have to come from the user.
    m.stage().models = Some(json!({ "hello": "you" }));
    assert_eq!(find(&s, None).await.unwrap_err().kind, ErrorKind::ModelNotFound);
    s.models = vec!["one".into()];
    let way = find(&s, None).await.unwrap();
    let models = client().catalogue(&s.profile("own-x", &way, "2026-12-25").unwrap(), None).await.unwrap();
    assert_eq!(models.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["one"]);
    // Taken, so that no other test gets it, and nobody listens there.
    let nobody = tokio::net::TcpSocket::new_v4().unwrap();
    nobody.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    s = Service { address: nobody.local_addr().unwrap().to_string(), ..Default::default() };
    let gone = find(&s, None).await.unwrap_err();
    assert!(!gone.reached && gone.message.contains("Start the program first"), "{gone}");
}

/// A company's proxy knows nothing about this computer, and nothing that stays here may leave through it.
/// The proxy is read from the environment at the start, so the question is asked in a program of its own.
#[test]
fn what_is_on_this_computer_is_never_asked_through_a_proxy() {
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "asks_with_a_proxy_that_leads_nowhere", "--ignored", "--nocapture"])
        .envs(["HTTP_PROXY", "http_proxy", "ALL_PROXY"].map(|name| (name, "http://127.0.0.1:9")))
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&out.stderr));
}

#[tokio::test]
#[ignore = "started by the test above"]
async fn asks_with_a_proxy_that_leads_nowhere() {
    assert!(std::env::var("HTTP_PROXY").is_ok());
    let mock = Mock::start(Duration::ZERO).await.unwrap();
    let list = client().catalogue(&profile(&mock, "openai_chat", ""), None).await.unwrap();
    assert!(!list.is_empty());
    // The other way does use it, or this test would show nothing.
    let through = reqwest::Client::builder().timeout(Duration::from_secs(5)).build().unwrap();
    assert!(through.get(format!("{}/models", mock.base_url())).send().await.is_err());
}

#[test]
fn only_this_computer_counts_as_near() {
    for (url, near) in [
        ("http://127.0.0.1:8080/v1", true),
        ("http://127.8.9.1/", true),
        ("http://localhost:11434/v1", true),
        ("http://LOCALHOST/", true),
        ("http://api.localhost/", true),
        ("http://[::1]:80/v1", true),
        ("https://example.com/v1", false),
        ("http://127.0.0.1.example.com/", false),
        ("http://localhost.example.com/", false),
        ("http://192.168.1.4:8080/", false),
        ("http://0.0.0.0/", false),
        ("not an address", false),
    ] {
        assert_eq!(providers::is_near(url), near, "{url}");
    }
}
