//! Answers that a program can go on from, in the format of OpenAI's Responses.

use super::*;

const PICTURE: &str = "data:image/png;base64,iVBORw0KGgo=";

impl Desk {
    async fn respond(&self, more: Value) -> Got {
        self.ask("/responses", with(json!({ "input": "Hi" }), more)).await
    }
    /// Something with an answer that is kept.
    async fn on(&self, method: Method, path: &str) -> Got {
        let r = self.client.request(method, format!("{}/responses/{path}", self.address)).bearer_auth(&self.key);
        got(r.send().await.unwrap()).await
    }
    /// All events of a stream. Each has its name and its number, and nothing comes after the last one.
    async fn stream(&self, more: Value) -> Vec<Value> {
        let r = self.send("/responses", &with(json!({ "input": "Hi", "stream": true }), more)).await;
        assert_eq!(r.status(), 200);
        let mut out: Vec<Value> = Vec::new();
        for one in r.text().await.unwrap().split("\n\n").filter(|b| !b.is_empty() && !b.starts_with(':')) {
            let (name, data) = one.split_once("\ndata: ").unwrap_or_else(|| panic!("{one}"));
            let data: Value = serde_json::from_str(data).unwrap();
            assert_eq!(name.strip_prefix("event: "), data["type"].as_str());
            assert_eq!(data["sequence_number"], out.len());
            out.push(data);
        }
        out
    }
    /// Asks until the answer looks like that.
    async fn until(&self, id: &str, test: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..1_000 {
            let (status, _, now) = self.on(Method::GET, id).await;
            assert_eq!(status, 200, "{now}");
            if test(&now) {
                return now;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("it never gets there: {}", self.on(Method::GET, id).await.2);
    }
}

fn id(answer: &Value) -> &str {
    answer["id"].as_str().unwrap_or_else(|| panic!("{answer}"))
}
fn words(answer: &Value) -> &str {
    answer["output"][0]["content"][0]["text"].as_str().unwrap_or_else(|| panic!("{answer}"))
}
fn after(answer: &Value, input: impl Into<Value>) -> Value {
    json!({ "previous_response_id": id(answer), "input": input.into() })
}
fn kinds(events: &[Value]) -> Vec<&str> {
    let mut out: Vec<&str> = events.iter().filter_map(|e| e["type"].as_str()?.strip_prefix("response.")).collect();
    out.dedup();
    out
}

/// What a model was sent the last time.
pub fn heard(mock: &Mock) -> Vec<String> {
    let seen = mock.seen();
    let all = seen.last().unwrap().body["messages"].as_array().unwrap().iter();
    let text = |m: &Value| m["content"].as_str().map_or_else(|| m["content"].to_string(), str::to_string);
    all.map(|m| format!("{}: {}", m["role"].as_str().unwrap(), text(m))).collect()
}

/// Answers as a provider sends them, piece by piece.
pub fn pieces(deltas: &[Value], end: &str) -> Reply {
    let piece = |delta: &Value, end: Value| {
        format!("data: {}\n\n", json!({ "choices": [{ "index": 0, "delta": delta, "finish_reason": end }] }))
    };
    let all: String = deltas.iter().map(|d| piece(d, Value::Null)).collect();
    Reply::sse(&format!("{all}{}data: [DONE]\n\n", piece(&json!({}), end.into())))
}

fn look() -> Value {
    json!([{ "type": "function", "name": "look", "description": "Looks.", "parameters": { "type": "object" }, "strict": true }])
}

#[tokio::test(flavor = "multi_thread")]
async fn a_conversation_goes_on_from_any_of_its_answers() {
    let mut h = House::new().await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0")])).await;
    mock.thinks(|body| {
        let asked = body["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "user").count();
        Some(Reply::Text(format!("Answer {asked}.")))
    });
    let d = h.programs(json!({})).await;

    let more = json!({ "instructions": "Be short.", "metadata": { "for": "a test" }, "temperature": 0.5, "max_output_tokens": 500 });
    let (status, headers, first) = d.respond(more).await;
    assert_eq!((status, headers.get("x-ignored-fields")), (200, None), "{first}");
    assert_eq!(headers["x-route-model"], "gpt-oss-120b");
    let message = format!("msg_{}", id(&first).strip_prefix("resp_").unwrap());
    let said = json!([{ "type": "output_text", "text": "Answer 1.", "annotations": [], "logprobs": [] }]);
    assert_eq!(
        first["output"],
        json!([{ "id": message, "type": "message", "status": "completed", "role": "assistant", "content": said }])
    );
    for (name, value) in json!({ "object": "response", "status": "completed", "error": null, "incomplete_details": null,
        "instructions": "Be short.", "metadata": { "for": "a test" }, "model": "orchestrator/smart", "parallel_tool_calls": true,
        "previous_response_id": null, "store": true, "background": false, "temperature": 0.5, "top_p": null, "max_output_tokens": 500,
        "tool_choice": "auto", "tools": [], "text": { "format": { "type": "text" } }, "truncation": "disabled" })
    .as_object()
    .unwrap()
    {
        assert_eq!(&first[name], value, "{name}");
    }
    let n = |name: &str| first["usage"][name].as_u64().unwrap();
    assert!(n("input_tokens") > 0 && n("total_tokens") == n("input_tokens") + n("output_tokens"), "{first}");
    assert!(first["completed_at"].as_i64().unwrap() >= first["created_at"].as_i64().unwrap());
    assert_eq!(heard(&mock), ["system: Be short.", "user: Hi"]);

    let (_, _, second) = d.respond(after(&first, "And then?")).await;
    assert_eq!((words(&second), &second["previous_response_id"]), ("Answer 2.", &first["id"]));
    assert_eq!(
        heard(&mock),
        ["user: Hi", "assistant: Answer 1.", "user: And then?"],
        "instructions are for one answer"
    );
    let (_, _, third) = d.respond(after(&second, "And then?")).await;
    assert_eq!(heard(&mock).len(), 5);
    // Another way from the same answer. What was said on the first way is not known there.
    d.respond(after(&first, "Or else?")).await;
    assert_eq!(heard(&mock), ["user: Hi", "assistant: Answer 1.", "user: Or else?"]);

    // It is still the same after a new start of the app.
    h.again(|_| {}).await;
    assert_eq!(d.on(Method::GET, id(&second)).await.2, second);
    d.respond(after(&second, "Still there?")).await;
    assert_eq!(heard(&mock).last().unwrap(), "user: Still there?");
    assert_eq!(heard(&mock).len(), 5);

    // Nobody else learns that it is there.
    let made = h.post("/keys", json!({ "name": "Other" })).await;
    let other =
        Desk { key: made["secret"].as_str().unwrap().into(), address: d.address.clone(), client: d.client.clone() };
    for got in [
        other.on(Method::GET, id(&second)).await,
        other.on(Method::DELETE, id(&second)).await,
        other.on(Method::POST, &format!("{}/cancel", id(&second))).await,
        d.on(Method::GET, "resp_nothing").await,
        d.on(Method::GET, &message).await,
    ] {
        assert_eq!((wrong(&got).0, wrong(&got).1), (404, "conversation_not_found"), "{}", got.2);
    }
    let got = other.respond(after(&second, "Hi")).await;
    assert_eq!((wrong(&got).0, wrong(&got).1, wrong(&got).2), (404, "conversation_not_found", "previous_response_id"));

    // What is not to be kept is not kept.
    let (status, _, loose) = d.respond(with(after(&first, "Quiet."), json!({ "store": false }))).await;
    assert_eq!((status, &loose["store"], words(&loose)), (200, &json!(false), "Answer 2."));
    assert_eq!(d.on(Method::GET, id(&loose)).await.0, 404);
    assert_eq!(d.respond(after(&loose, "Hi")).await.0, 404);

    let (status, _, gone) = d.on(Method::DELETE, id(&second)).await;
    assert_eq!((status, gone), (200, json!({ "id": id(&second), "object": "response.deleted", "deleted": true })));
    assert_eq!((d.on(Method::GET, id(&second)).await.0, d.on(Method::DELETE, id(&second)).await.0), (404, 404));
    assert_eq!(d.respond(after(&third, "Hi")).await.0, 404, "a conversation without its middle is another one");
    assert_eq!(d.respond(after(&first, "Hi")).await.0, 200);
    let got = d.on(Method::POST, &format!("{}/cancel", id(&first))).await;
    assert_eq!((wrong(&got).0, wrong(&got).1), (400, "invalid_request"), "it was not in the background");
    let got = d.on(Method::GET, &format!("{}?stream=true", id(&first))).await;
    assert_eq!((wrong(&got).0, wrong(&got).1, wrong(&got).2), (400, "unsupported_feature", "stream"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stream_tells_every_step_in_the_official_order() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0"), model("gpt-oss-20b", "0")])).await;
    h.set(json!({ "routing": { "max_wait_seconds": 0, "max_attempts": 1 } })).await;
    let d = h.programs(json!({})).await;

    mock.will("", [Reply::Text("One two three four".into())]);
    let all = d.stream(json!({})).await;
    let message = [
        "output_item.added",
        "content_part.added",
        "output_text.delta",
        "output_text.done",
        "content_part.done",
        "output_item.done",
    ];
    let around = |inner: &[&'static str], last: &'static str| [&["created", "in_progress"], inner, &[last]].concat();
    assert_eq!(kinds(&all), around(&message, "completed"));
    let text: String = all.iter().filter_map(|e| e["delta"].as_str()).collect();
    assert_eq!(text, "One two three four");
    let (begins, whole) = (&all[0]["response"], &all.last().unwrap()["response"]);
    assert_eq!(
        (&begins["id"], &begins["status"], &begins["output"], &begins["usage"], &begins["completed_at"]),
        (&whole["id"], &json!("in_progress"), &json!([]), &Value::Null, &Value::Null)
    );
    assert_eq!((words(whole), &whole["status"]), ("One two three four", &json!("completed")));
    assert_eq!(&d.on(Method::GET, id(whole)).await.2, whole);
    let item = &whole["output"][0];
    for e in &all[2..all.len() - 1] {
        assert_eq!(e["output_index"], 0);
        assert!(e["item_id"] == item["id"] || e["item"]["id"] == item["id"], "{e}");
        assert!(e["item"].is_object() || e["content_index"] == 0, "{e}");
    }
    let of = |kind: &str| all.iter().find(|e| e["type"] == format!("response.{kind}")).unwrap();
    assert_eq!(
        (&of("output_text.done")["text"], &of("content_part.done")["part"]),
        (&json!(text), &item["content"][0])
    );
    assert_eq!(&of("output_item.done")["item"], item);
    assert_eq!(
        (&of("output_item.added")["item"]["status"], &of("output_item.added")["item"]["content"]),
        (&json!("in_progress"), &json!([]))
    );

    // Words first, then the calls, each of them whole.
    let call = |i: u32| json!({ "index": i, "id": format!("c{i}"), "type": "function", "function": { "name": "look", "arguments": format!("{{\"at\":{i}}}") } });
    mock.will(
        "",
        [pieces(&[json!({ "content": "I look." }), json!({ "tool_calls": [call(0), call(1)] })], "tool_calls")],
    );
    let all = d.stream(json!({ "tools": look() })).await;
    let of_a_call =
        ["output_item.added", "function_call_arguments.delta", "function_call_arguments.done", "output_item.done"];
    assert_eq!(kinds(&all), around(&[&message[..], &of_a_call, &of_a_call].concat(), "completed"));
    let whole = &all.last().unwrap()["response"];
    let out = whole["output"].as_array().unwrap();
    assert_eq!((out.len(), words(whole), &whole["tools"]), (3, "I look.", &look()));
    let rest = id(whole).strip_prefix("resp_").unwrap();
    for (i, item) in out[1..].iter().enumerate() {
        let of_it: Vec<&Value> = all.iter().filter(|e| e["output_index"] == i + 1).collect();
        assert_eq!(item["id"], format!("fc_{rest}_{i}"));
        assert_eq!(
            (&item["type"], &item["name"], &item["arguments"]),
            (&json!("function_call"), &json!("look"), &json!(format!("{{\"at\":{i}}}")))
        );
        assert!(item["call_id"].as_str().is_some_and(|c| !c.is_empty()), "{item}");
        assert_eq!((&of_it[0]["item"]["arguments"], &of_it[0]["item"]["call_id"]), (&json!(""), &item["call_id"]));
        assert_eq!((&of_it[1]["delta"], &of_it[2]["arguments"]), (&item["arguments"], &item["arguments"]));
        assert_eq!((&of_it[1]["item_id"], &of_it[3]["item"]), (&item["id"], item));
    }

    // A limit cut it off, and the model declines: both say so, and neither looks like a whole answer.
    mock.will("", [pieces(&[json!({ "content": "One two" })], "length")]);
    let all = d.stream(json!({ "max_output_tokens": 20 })).await;
    assert_eq!(kinds(&all), around(&message, "incomplete"));
    let whole = &all.last().unwrap()["response"];
    assert_eq!(
        (&whole["incomplete_details"]["reason"], &whole["output"][0]["status"]),
        (&json!("max_output_tokens"), &json!("incomplete"))
    );
    assert_eq!(d.respond(after(whole, "Go on")).await.0, 200, "its words are there");
    mock.thinks(|_| Some(pieces(&[], "content_filter")));
    let all = d.stream(json!({})).await;
    let refusal = [
        "output_item.added",
        "content_part.added",
        "refusal.delta",
        "refusal.done",
        "content_part.done",
        "output_item.done",
    ];
    assert_eq!(kinds(&all), around(&refusal, "incomplete"));
    let whole = &all.last().unwrap()["response"];
    assert_eq!(whole["incomplete_details"]["reason"], "content_filter");
    assert_eq!(whole["output"][0]["content"][0]["type"], "refusal");
    let (status, _, body) = d.respond(json!({})).await;
    assert_eq!(
        (status, &body["status"], &body["output"][0]["content"]),
        (200, &json!("incomplete"), &whole["output"][0]["content"])
    );

    // Before the first word it is an ordinary error.
    mock.thinks(|_| Some(Reply::error(402, "Insufficient credits")));
    let got = d.respond(json!({ "stream": true, "model": "gpt-oss-120b" })).await;
    assert_eq!((wrong(&got).0, wrong(&got).3), (503, false), "{}", got.2);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_that_broke_off_is_never_taken_for_a_whole_one() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0"), model("gpt-oss-20b", "0")])).await;
    h.set(json!({ "routing": { "max_wait_seconds": 0, "max_attempts": 1 } })).await;
    let d = h.programs(json!({})).await;

    mock.will("gpt-oss-20b", [Reply::Cut("One two three four five six".into())]);
    let all = d.stream(json!({ "model": "gpt-oss-20b" })).await;
    assert_eq!(kinds(&all).last(), Some(&"failed"), "{all:?}");
    let whole = &all.last().unwrap()["response"];
    // Programs ask again when they read this name.
    assert_eq!((&whole["status"], &whole["error"]["code"]), (&json!("failed"), &json!("server_error")));
    assert!(whole["error"]["message"].as_str().is_some_and(|m| !m.is_empty()) && whole["output"] == json!([]));
    assert_eq!(&d.on(Method::GET, id(whole)).await.2, whole);
    let got = d.respond(after(whole, "Go on")).await;
    assert_eq!(wrong(&got), (409, "conversation_conflict", "previous_response_id", false));

    // The program has gone in the middle of it.
    mock.will("gpt-oss-120b", [Reply::Hang("One two three four five six".into())]);
    let r = d.send("/responses", &json!({ "input": "Hi", "stream": true, "model": "gpt-oss-120b" })).await;
    let all = events(r, |e| e["type"] == "response.output_text.delta").await;
    let one = id(&all[0]["response"]).to_string();
    let gone = d.until(&one, |now| now["status"] != "in_progress").await;
    assert_eq!((&gone["status"], &gone["error"], &gone["output"]), (&json!("cancelled"), &Value::Null, &json!([])));
}

#[tokio::test(flavor = "multi_thread")]
async fn calls_of_tools_go_there_and_back() {
    let h = House::new().await;
    // One of the families that are told several calls at once.
    let mock = h.connect("groq", json!([model("glm-5.3", "0")])).await;
    let d = h.programs(json!({})).await;
    let roles = || heard(&mock).iter().map(|m| m.split(':').next().unwrap().to_string()).collect::<Vec<_>>();

    let two = || Reply::Tools(vec![("look".into(), "{\"at\":1}".into()), ("look".into(), "{\"at\":2}".into())]);
    let call = |i: u32| json!({ "index": i, "id": format!("c{i}"), "type": "function", "function": { "name": "look", "arguments": format!("{{\"at\":{i}}}") } });
    let thinks = json!({ "reasoning_content": "Two places." });
    mock.will("", [pieces(&[thinks, json!({ "tool_calls": [call(1), call(2)] })], "tool_calls")]);
    let (_, _, first) = d.respond(json!({ "tools": look() })).await;
    assert!(!first.to_string().contains("Two places."), "what it only thought is not the answer: {first}");
    let calls: Vec<Value> = first["output"].as_array().unwrap().iter().map(|c| c["call_id"].clone()).collect();
    assert_eq!(calls.len(), 2, "{first}");
    let result =
        |call: &Value, output: Value| json!({ "type": "function_call_output", "call_id": call, "output": output });

    // In whatever order they come, the results stand right behind the calls. A picture is shown after all of them.
    mock.will("", [Reply::Text("Two birds.".into())]);
    let shown = json!([{ "type": "input_text", "text": "a bird" }, { "type": "input_image", "image_url": PICTURE, "detail": "auto" }]);
    let input = json!([result(&calls[1], json!("another bird")), { "role": "user", "content": "Quick!" }, result(&calls[0], shown)]);
    let (status, _, body) = d.respond(with(after(&first, input), json!({ "tools": look() }))).await;
    assert_eq!(
        (status, roles()),
        (200, ["user", "assistant", "tool", "tool", "user"].map(String::from).to_vec()),
        "{body}"
    );
    let last = heard(&mock).pop().unwrap();
    assert!(last.contains("iVBORw0KGgo") && last.contains("Quick!"), "{last}");
    let sent = mock.seen().last().unwrap().body.clone();
    assert_eq!(sent["messages"][1]["reasoning_content"], "Two places.", "the same model gets its thoughts back");

    for (input, field, says) in [
        (
            json!([result(&calls[0], json!("a"))]),
            "input",
            format!("No tool output found for function call {}.", calls[1].as_str().unwrap()),
        ),
        (
            json!([result(&json!("nope"), json!("a"))]),
            "input[0]",
            "No tool call found for function call output with call_id nope.".into(),
        ),
        (json!("Never mind."), "input", "No tool output found".into()),
        (json!([{ "role": "assistant", "content": "I looked." }]), "input[0]", "No tool output found".into()),
        (json!([{ "type": "function_call_output", "output": "a" }]), "input[0]", "call_id".into()),
        (json!([result(&calls[0], json!(7))]), "input[0]", "a text or a list".into()),
    ] {
        let got = d.respond(after(&first, input.clone())).await;
        assert_eq!(
            (wrong(&got).0, wrong(&got).1, wrong(&got).2),
            (400, "invalid_request", field),
            "{input}: {}",
            got.2
        );
        assert!(got.2["error"]["message"].as_str().unwrap().contains(&says), "{input}: {}", got.2);
    }
    mock.will("", [two()]);
    let (_, _, one) = d.respond(json!({ "tools": look(), "parallel_tool_calls": false })).await;
    assert_eq!(one["output"].as_array().unwrap().len(), 1);
    let answers = json!([result(&one["output"][0]["call_id"], json!("a bird"))]);
    assert_eq!(d.respond(after(&one, answers)).await.0, 200, "nobody waits for a call that was never told");

    // The whole conversation in every request, as agent programs send it that keep it themselves.
    mock.will("", [Reply::Text("A bird.".into())]);
    let input = json!([
        { "role": "developer", "content": "You look at things." },
        { "role": "user", "content": [{ "type": "input_text", "text": "What is there?" }] },
        { "type": "reasoning", "id": "rs_1", "summary": [], "encrypted_content": "abc" },
        { "type": "message", "role": "assistant", "id": "msg_1", "status": "completed", "content": [{ "type": "output_text", "text": "I look.", "annotations": [] }] },
        { "type": "function_call", "id": "fc_1", "call_id": "c1", "name": "look", "arguments": "{\"at\":1}", "status": "completed" },
        { "type": "function_call_output", "call_id": "c1", "output": "a bird" }
    ]);
    let agent = json!({ "model": "orchestrator/coding", "input": input, "stream": true, "store": false, "prompt_cache_key": "session-1", "max_output_tokens": 4096,
        "tools": look(), "tool_choice": "auto", "reasoning": { "effort": "medium", "summary": "auto" }, "include": ["reasoning.encrypted_content"] });
    let r = d.send("/responses", &agent).await;
    assert_eq!(r.headers()["x-ignored-fields"], "include, reasoning.summary");
    let all = events(r, |e| e["type"] == "response.completed").await;
    assert_eq!(words(&all.last().unwrap()["response"]), "A bird.");
    assert_eq!(
        heard(&mock),
        ["system: You look at things.", "user: What is there?", "assistant: I look.", "tool: a bird"]
    );
    let sent = mock.seen().last().unwrap().body.clone();
    assert_eq!(
        (&sent["messages"][2]["tool_calls"][0]["id"], &sent["messages"][3]["tool_call_id"]),
        (&json!("c1"), &json!("c1"))
    );

    // Items that are kept here can be named instead of sent.
    let call = json!({ "index": 0, "id": "c9", "type": "function", "function": { "name": "look", "arguments": "{}" } });
    mock.will("", [pieces(&[json!({ "content": "Let me see." }), json!({ "tool_calls": [call] })], "tool_calls")]);
    let (_, _, kept) = d.respond(json!({ "tools": look() })).await;
    let item = |i: usize| json!({ "type": "item_reference", "id": kept["output"][i]["id"] });
    let input = json!([{ "role": "user", "content": "Hi" }, item(0), item(1), result(&kept["output"][1]["call_id"], json!("a tree"))]);
    assert_eq!(d.respond(json!({ "input": input })).await.0, 200);
    assert_eq!(heard(&mock), ["user: Hi", "assistant: Let me see.", "tool: a tree"]);
    let got = d.respond(json!({ "input": [{ "id": "msg_nothing" }] })).await;
    assert_eq!((wrong(&got).0, wrong(&got).1, wrong(&got).2), (404, "conversation_not_found", "input[0]"));
}

#[tokio::test(flavor = "multi_thread")]
async fn what_this_format_asks_for_is_not_left_out_quietly_either() {
    let h = House::new().await;
    let reads = json!({ "input_modalities": ["text", "file"], "output_modalities": ["text"] });
    let reader = with(model("glm-5.3", "0"), json!({ "architecture": reads }));
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0"), reader])).await;
    mock.thinks(|_| Some(Reply::Text("{\"a\":1}".into())));
    let d = h.programs(json!({})).await;
    for (more, field) in [
        (json!({ "conversation": "conv_1" }), "conversation"),
        (json!({ "prompt": { "id": "pmpt_1" } }), "prompt"),
        (json!({ "context_management": [{ "type": "compaction" }] }), "context_management"),
        (json!({ "moderation": { "model": "x" } }), "moderation"),
        (json!({ "top_logprobs": 2 }), "top_logprobs"),
        (json!({ "include": ["message.output_text.logprobs"] }), "include"),
        (json!({ "tools": [{ "type": "web_search" }] }), "tools[0]"),
        (json!({ "tools": [look()[0], { "type": "custom", "name": "x" }] }), "tools[1]"),
        (json!({ "text": { "format": { "type": "grammar" } } }), "text.format"),
        (json!({ "background": true }), "background"),
        (json!({ "input": [{ "type": "web_search_call", "id": "ws_1" }] }), "input[0]"),
        (
            json!({ "input": [{ "role": "user", "content": [{ "type": "input_image", "image_url": "https://example.com/a.png" }] }] }),
            "input[0]",
        ),
        (
            json!({ "input": [{ "role": "user", "content": [{ "type": "input_image", "file_id": "file_1" }] }] }),
            "input[0]",
        ),
        (
            json!({ "input": [{ "role": "user", "content": [{ "type": "input_file", "file_url": "https://example.com/a.pdf" }] }] }),
            "input[0]",
        ),
    ] {
        let got = d.respond(more.clone()).await;
        assert_eq!(
            (wrong(&got).0, wrong(&got).1, wrong(&got).2),
            (400, "unsupported_feature", field),
            "{more}: {}",
            got.2
        );
    }
    for (more, field) in [
        (json!({ "input": [] }), "input"),
        (json!({ "input": "" }), "input"),
        (json!({ "input": null }), "input"),
        (json!({ "input": 5 }), "input"),
        (json!({ "input": [{ "role": "wizard", "content": "Hi" }] }), "input[0]"),
        (json!({ "tools": [{ "type": "function" }] }), "tools[0]"),
        (json!({ "metadata": "x" }), "metadata"),
        (json!({ "instructions": ["x"] }), "instructions"),
        (json!({ "store": "no" }), "store"),
        (json!({ "max_output_tokens": -1 }), "max_output_tokens"),
        (json!({ "previous_response_id": 5 }), "previous_response_id"),
    ] {
        let got = d.respond(more.clone()).await;
        assert_eq!((wrong(&got).0, wrong(&got).1, wrong(&got).2), (400, "invalid_request", field), "{more}: {}", got.2);
    }
    assert_eq!(mock.seen().len(), 0, "nothing of that went to a provider");

    let form = json!({ "type": "json_schema", "name": "a", "schema": { "type": "object", "properties": { "a": { "type": "integer" } } }, "strict": true });
    let usual = json!({ "text": { "format": form, "verbosity": null }, "reasoning": null, "truncation": "disabled", "service_tier": "auto", "user": "me",
        "safety_identifier": "x", "include": [], "top_p": 0.9, "stream_options": null });
    let (status, headers, body) = d.respond(usual).await;
    assert_eq!((status, words(&body), &body["text"]["format"]), (200, "{\"a\":1}", &form), "{body}");
    assert_eq!(headers["x-ignored-fields"], "truncation");
    let sent = mock.seen().last().unwrap().body.clone();
    assert_eq!(
        (&sent["response_format"]["json_schema"]["schema"], &sent["top_p"]),
        (&form["schema"], &json!(0.9)),
        "{sent}"
    );
    let (_, headers, _) =
        d.respond(json!({ "text": { "verbosity": "low" }, "truncation": "auto", "max_tool_calls": 3 })).await;
    assert_eq!(headers["x-ignored-fields"], "truncation, max_tool_calls, text.verbosity");
    let file = json!([{ "role": "user", "content": [{ "type": "input_file", "filename": "a.txt", "file_data": "data:text/plain;base64,aGVyb24=" }, { "type": "input_text", "text": "Read it." }] }]);
    let (status, _, body) = d.respond(json!({ "input": file })).await;
    assert!(status == 200 && heard(&mock)[0].contains("aGVyb24="), "{:?} {body}", heard(&mock));
    assert_eq!(d.on(Method::GET, &format!("{}/input_items", id(&body))).await.0, 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn work_of_the_app_goes_on_in_the_same_conversation() {
    let h = House::new().await;
    let root = h.folder.join("work");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("notes.txt"), "The code word is heron.\n").unwrap();
    let project = h.post("/projects", json!({ "root": root, "permission_mode": "READ_ONLY" })).await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0"), model("glm-5.3", "0")])).await;
    let d = h.programs(json!({ "project_id": project["id"] })).await;
    mock.thinks(|body| {
        let all = body["messages"].to_string();
        Some(if body["tools"].is_array() && !all.contains("heron") {
            Reply::Tools(vec![("read_file".into(), "{\"path\":\"notes.txt\"}".into())])
        } else {
            Reply::Text(if all.contains("heron") { "It is heron." } else { "Blue." }.into())
        })
    });
    let chats = async || h.get("/conversations?archived=true").await.as_array().unwrap().len();
    let read = "Read notes.txt. What is the code word?";
    let (status, headers, first) =
        d.respond(json!({ "input": read, "temperature": 0, "instructions": "One sentence." })).await;
    assert_eq!((status, words(&first), &first["usage"]), (200, "It is heron.", &Value::Null), "{first}");
    assert_eq!(
        (&first["routing"]["status"], headers["x-ignored-fields"].to_str().unwrap()),
        (&json!("COMPLETED"), "temperature")
    );
    let run = h.get(&format!("/runs/{}", first["routing"]["run_id"].as_str().unwrap())).await["run"].clone();
    let chat = run["conversation_id"].as_str().unwrap().to_string();

    let all = d.stream(with(after(&first, "Say it again."), json!({ "instructions": "In capitals." }))).await;
    let second = &all.last().unwrap()["response"];
    assert_eq!((words(second), chats().await), ("It is heron.", 1), "{second}");
    let talk = async |id: &str| -> Vec<String> {
        let open = h.get(&format!("/conversations/{id}")).await;
        let all = open["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "user");
        all.map(|m| m["parts"][0]["text"].as_str().unwrap().to_string()).collect()
    };
    assert_eq!(
        talk(&chat).await,
        [&format!("{read}\n\nKeep to this:\nOne sentence."), "Say it again.\n\nKeep to this:\nIn capitals."]
    );

    // Somebody goes on from the first answer once more. That is another conversation, and the first one stays as it is.
    let (_, _, third) = d.respond(after(&first, "Or this way?")).await;
    let run = h.get(&format!("/runs/{}", third["routing"]["run_id"].as_str().unwrap())).await["run"].clone();
    assert_eq!(
        (chats().await, talk(run["conversation_id"].as_str().unwrap()).await),
        (2, vec![read.into(), "Or this way?".to_string()])
    );
    assert_eq!(talk(&chat).await.len(), 2);

    // Longer work can go on while nobody waits.
    let later = json!({ "model": "orchestrator/consensus", "input": "Which colour?", "background": true });
    let (status, _, begun) = d.respond(later.clone()).await;
    assert_eq!((status, &begun["background"]), (200, &json!(true)), "{begun}");
    let done = d.until(id(&begun), |now| now["status"] != "in_progress").await;
    assert_eq!((&done["status"], words(&done)), (&json!("completed"), "It is heron."), "{done}");
    for (more, field) in [(json!({ "stream": true }), "background"), (json!({ "store": false }), "store")] {
        let got = d.respond(with(later.clone(), more)).await;
        assert_eq!((wrong(&got).0, wrong(&got).2), (400, field), "{}", got.2);
    }
    let silent = after(&first, json!([{ "role": "developer", "content": "Be kind." }]));
    assert_eq!(
        (wrong(&d.respond(silent.clone()).await).2, d.respond(silent).await.0),
        ("input", 400),
        "nobody asks anything"
    );
    let own = json!({ "model": "orchestrator/consensus", "tools": look() });
    assert_eq!(wrong(&d.respond(own).await).2, "tools");
    let form = json!({ "text": { "format": { "type": "json_object" } } });
    assert_eq!(wrong(&d.respond(form).await).2, "text.format");
    let got = d.chat(json!({ "response_format": { "type": "json_object" } })).await;
    assert_eq!((wrong(&got).0, wrong(&got).2), (400, "response_format"));
    assert_eq!(chats().await, 3, "what is refused leaves nothing behind");

    // The user stops the work in the app. Asking again would only begin it once more.
    mock.thinks(|_| Some(Reply::Hang("Hm".into())));
    let (_, _, begun) = d.respond(later).await;
    let run = begun["routing"]["run_id"].as_str().unwrap().to_string();
    assert!(h.call(Method::POST, &format!("/runs/{run}/cancel"), None).await.0.is_success());
    let done = d.until(id(&begun), |now| now["status"] != "in_progress").await;
    assert_eq!((&done["status"], &done["error"]), (&json!("cancelled"), &Value::Null), "{done}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_for_a_website_waits_until_the_user_brings_the_answer() {
    let mut h = House::new().await;
    let d = h.programs(json!({ "by_hand": true })).await;
    let got = d.respond(json!({ "model": "web/chatgpt" })).await;
    assert_eq!(wrong(&got), (409, "intervention_required", "model", false));
    assert!(got.2["error"]["message"].as_str().unwrap().contains("\"background\": true"), "{}", got.2);

    let by_hand = |more: Value| with(json!({ "model": "web/chatgpt", "background": true }), more);
    let waits = |now: &Value| now["routing"]["status"] == "WAITING_FOR_ANSWER";
    let question = json!({ "input": "How tall is the tallest tree?", "instructions": "In metres.", "temperature": 0.2, "reasoning": { "effort": "high" } });
    let (status, headers, first) = d.respond(by_hand(question)).await;
    assert_eq!((status, &first["status"], &first["output"]), (200, &json!("in_progress"), &json!([])), "{first}");
    assert_eq!(headers["x-ignored-fields"], "temperature, reasoning.effort");
    let now = d.until(id(&first), waits).await;
    let at = &now["routing"];
    assert_eq!((&at["by_hand"], &at["website"]), (&json!(true), &json!("chatgpt")));
    assert!(at["waits_until"].as_i64().unwrap() > now["created_at"].as_i64().unwrap() + 23 * 3_600, "{now}");
    let got = d.respond(by_hand(after(&first, "Hurry!"))).await;
    assert_eq!((wrong(&got).0, wrong(&got).1), (409, "conversation_conflict"), "there is nothing to go on from yet");

    // The user carries it, and the app may be closed in between.
    h.again(|_| {}).await;
    assert_eq!(d.on(Method::GET, id(&first)).await.2["status"], "in_progress");
    let errand = async |h: &House| h.get("/by-hand").await["errands"][0].clone();
    let e = errand(&h).await;
    let text = e["text"].as_str().unwrap();
    assert!(text.contains("How tall is the tallest tree?") && text.contains("In metres."), "{text}");
    let bring = |e: &Value| format!("/errands/{}/answer", e["id"].as_str().unwrap());
    h.post(&bring(&e), json!({ "text": "116 metres.", "address": "https://chatgpt.com/c/1", "model": "GPT-6" })).await;
    let (_, _, done) = d.on(Method::GET, id(&first)).await;
    assert_eq!((&done["status"], words(&done), &done["usage"]), (&json!("completed"), "116 metres.", &Value::Null));
    assert_eq!((&done["routing"]["website"], done["routing"].get("waits_until")), (&json!("chatgpt"), None), "{done}");
    assert_eq!(done["routing"]["answered_by"], "ChatGPT (GPT-6), by hand");
    assert_eq!(d.on(Method::GET, id(&first)).await.2, done, "it never changes again");

    // The chat there goes on, and only what is new has to be carried.
    let (_, _, second) = d.respond(by_hand(after(&done, "And the oldest?"))).await;
    d.until(id(&second), waits).await;
    let e = errand(&h).await;
    assert_eq!((&e["text"], &e["goes_on"]["number"]), (&json!("And the oldest?"), &json!(1)), "{e}");
    h.post(&bring(&e), json!({ "text": "4,900 years, and", "partial": true })).await;
    let (_, _, half) = d.on(Method::GET, id(&second)).await;
    assert_eq!((&half["status"], words(&half)), (&json!("incomplete"), "4,900 years, and"));

    // The program changes its mind, by either way, and nobody has to carry it any more.
    for (method, path) in [(Method::POST, "/cancel"), (Method::DELETE, "")] {
        let (_, _, asked) = d.respond(by_hand(json!({}))).await;
        d.until(id(&asked), waits).await;
        let (status, _, body) = d.on(method, &format!("{}{path}", id(&asked))).await;
        assert!(status == 200 && (body["status"] == "cancelled" || body["deleted"] == true), "{body}");
        assert_eq!(errand(&h).await, Value::Null, "{path}");
    }

    // Who may not, and where nothing may go.
    let made = h.post("/keys", json!({ "name": "Other" })).await;
    let mut other =
        Desk { key: made["secret"].as_str().unwrap().into(), address: d.address.clone(), client: d.client.clone() };
    let got = other.respond(by_hand(json!({}))).await;
    assert_eq!((wrong(&got).0, wrong(&got).1, wrong(&got).2), (403, "permission_required", "model"));
    let root = h.folder.join("secret");
    std::fs::create_dir_all(&root).unwrap();
    let project = h.post("/projects", json!({ "root": root, "sensitivity": "private" })).await;
    let made =
        h.post("/keys", json!({ "name": "Secret", "scopes": { "by_hand": true, "project_id": project["id"] } })).await;
    other.key = made["secret"].as_str().unwrap().into();
    let got = other.respond(by_hand(json!({}))).await;
    assert_eq!((wrong(&got).0, wrong(&got).1), (403, "permission_required"), "{}", got.2);
    // Where it may go, the question still goes alone, without anything the app knows about the project.
    let of_project = format!("/projects/{}", project["id"].as_str().unwrap());
    h.call(Method::PATCH, &of_project, Some(json!({ "sensitivity": "normal" }))).await;
    let (_, _, asked) = other.respond(by_hand(json!({}))).await;
    other.until(id(&asked), waits).await;
    assert_eq!((&errand(&h).await["text"], h.get("/runs").await[0]["project_id"].clone()), (&json!("Hi"), Value::Null));
    assert_eq!(other.on(Method::DELETE, id(&asked)).await.0, 200);
    let got = d.respond(by_hand(json!({ "tools": look() }))).await;
    assert_eq!((wrong(&got).0, wrong(&got).1, wrong(&got).2), (400, "unsupported_feature", "tools"));
    h.set(json!({ "by_hand": { "off": ["chatgpt"] } })).await;
    let got = d.respond(by_hand(json!({}))).await;
    assert_eq!((wrong(&got).0, wrong(&got).1), (403, "provider_disabled"));
    assert_eq!(errand(&h).await, Value::Null, "nothing of that waits for the user");
}

#[tokio::test(flavor = "multi_thread")]
async fn work_that_failed_is_not_begun_again_by_a_library() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0"), model("glm-5.3", "0")])).await;
    h.set(json!({ "routing": { "max_wait_seconds": 0 } })).await;
    mock.thinks(|_| Some(Reply::error(402, "Insufficient credits")));
    let d = h.programs(json!({})).await;
    let team = json!({ "model": "orchestrator/consensus" });

    let got = d.chat(team.clone()).await;
    assert_eq!((wrong(&got).0, wrong(&got).1, wrong(&got).3), (503, "run_failed", false), "{}", got.2);
    let r = d.send("/chat/completions", &with(json!({ "messages": hi(), "stream": true }), team.clone())).await;
    let all = events(r, |e| e["error"].is_object()).await;
    let e = &all.last().unwrap()["error"];
    assert_eq!((&e["code"], &e["type"]), (&json!("run_failed"), &json!("run_error")), "some go by the type alone");
    let all = d.stream(team.clone()).await;
    let whole = &all.last().unwrap()["response"];
    assert_eq!((kinds(&all).pop(), &whole["error"]["code"]), (Some("failed"), &json!("run_failed")));
    let got = d.respond(team).await;
    assert_eq!((wrong(&got).0, wrong(&got).1, wrong(&got).3), (503, "run_failed", false), "{}", got.2);
}

#[tokio::test(flavor = "multi_thread")]
async fn no_word_gets_lost_on_the_way_to_a_slow_program() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0"), model("glm-5.3", "0")])).await;
    let long: Vec<String> = (0..9_000).map(|n| format!("word{n}")).collect();
    let long = long.join(" ");
    let answer = long.clone();
    mock.thinks(move |_| Some(Reply::Text(answer.clone())));
    let d = h.programs(json!({})).await;
    let team = json!({ "model": "orchestrator/consensus", "input": "Hi", "stream": true });
    // Something else happens in the app all the time.
    let hub = h.app.desk.hub.clone();
    let other = tokio::spawn(async move {
        loop {
            hub.changed("projects");
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    });
    // One takes breaks at the beginning, as a program does that shows something on a slow screen. The other is quick.
    for breaks in [8, 0] {
        let mut r = d.send("/responses", &team).await;
        let mut all = Vec::new();
        for n in 0.. {
            let Some(piece) = r.chunk().await.unwrap() else { break };
            all.extend_from_slice(&piece);
            if n < breaks {
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
        }
        let all = String::from_utf8(all).unwrap();
        let events = all.lines().filter_map(|l| serde_json::from_str::<Value>(l.strip_prefix("data: ")?).ok());
        let said: String = events
            .filter(|e| e["type"] == "response.output_text.delta")
            .map(|e| e["delta"].as_str().unwrap().to_string())
            .collect();
        let (there, wanted) = (said.split(' ').count(), long.split(' ').count());
        assert!(said == long, "with {breaks} breaks: {there} of {wanted} words");
    }
    other.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_user_sees_how_much_is_kept_for_a_program_and_can_delete_it() {
    let h = House::new().await;
    let mock = h.connect("groq", json!([model("gpt-oss-120b", "0")])).await;
    mock.thinks(|_| Some(Reply::Text("Yes.".into())));
    let d = h.programs(json!({ "by_hand": true })).await;
    let other = d.other(&h).await;
    let kept = async || -> Vec<(i64, i64)> {
        let keys = h.get("/keys").await;
        let one = |k: &Value| (k["kept"]["answers"].as_i64().unwrap(), k["kept"]["bytes"].as_i64().unwrap());
        keys.as_array().unwrap().iter().map(one).collect()
    };
    assert_eq!(kept().await, [(0, 0), (0, 0)]);

    let hi = json!({ "input": "Hi" });
    let named = |name| [("Idempotency-Key", name)];
    let first = got(d.with_headers("/responses", &named("a"), hi.clone()).await).await.2;
    d.with_headers("/chat/completions", &[("X-Conversation-ID", "tea")], json!({ "messages": super::hi() })).await;
    let theirs = got(other.with_headers("/responses", &named("a"), hi.clone()).await).await.2;
    let waits = d.respond(json!({ "model": "web/chatgpt", "background": true })).await.2;
    assert_eq!(d.respond(json!({ "store": false })).await.0, 200, "this one is not kept");
    let before = kept().await;
    assert_eq!((before[0].0, before[1].0), (3, 1));
    assert!(before[0].1 > before[1].1 && before[1].1 > 0, "{before:?}");

    let keys = h.get("/keys").await;
    let (status, _) = h.call(Method::DELETE, &format!("/keys/{}/answers", id(&keys[0])), None).await;
    assert!(status.is_success());
    let now = kept().await;
    assert_eq!(
        (now[0].0, now[1]),
        (1, before[1]),
        "the question that still waits, and everything of the other program"
    );
    assert_eq!(d.on(Method::GET, id(&waits)).await.0, 200);
    assert_eq!(wrong(&d.respond(after(&first, "And?")).await).1, "conversation_not_found");
    assert_eq!(other.respond(after(&theirs, "And?")).await.0, 200);

    // It does not come back through a request that comes again either.
    let asked = mock.seen().len();
    let anew = got(d.with_headers("/responses", &named("a"), hi.clone()).await).await.2;
    assert_ne!(id(&anew), id(&first));
    let same = got(other.with_headers("/responses", &named("a"), hi.clone()).await).await.2;
    assert_eq!((id(&same), mock.seen().len()), (id(&theirs), asked + 1));

    // What is still being written goes on, and whoever asks for it again joins.
    let slow = Reply::Late(Duration::from_millis(600), Box::new(Reply::Text("Slowly.".into())));
    mock.will("gpt-oss-120b", [slow]);
    let headers = named("b");
    let one = async { got(d.with_headers("/responses", &headers, hi.clone()).await).await.2 };
    let two = async {
        while mock.seen().len() < asked + 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(h.call(Method::DELETE, &format!("/keys/{}/answers", id(&keys[0])), None).await.0.is_success());
        got(d.with_headers("/responses", &headers, hi.clone()).await).await.2
    };
    let (one, two) = tokio::join!(one, two);
    assert_eq!((words(&one), id(&one)), ("Slowly.", id(&two)));
    assert_eq!(mock.seen().len(), asked + 2);
}
