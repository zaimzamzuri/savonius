use super::*;
use crate::{Peer, Target};
use axum::body::Bytes;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use std::sync::Mutex;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

fn shown() -> Shown {
    let input = json!({ "type": "object", "required": ["cups"], "additionalProperties": false,
        "properties": { "cups": { "type": "integer" }, "tea": { "type": "string" } } });
    let brew = Tool {
        name: "brew".into(),
        title: "Brew tea".into(),
        description: "Makes tea.".into(),
        input,
        ..Default::default()
    };
    let look = Tool { name: "look".into(), input: json!({ "type": "object" }), read_only: true, ..Default::default() };
    let me = Me { name: "app".into(), title: "The App".into(), version: "1.2.3".into() };
    Shown { me, instructions: "Ask for tea.".into(), tools: vec![brew, look] }
}

async fn run(name: String, args: Value) -> Said {
    if args["cups"] == 0 {
        return Said { text: "No tea without a cup.".into(), failed: true };
    }
    Said { text: format!("{name} {args}"), failed: false }
}

async fn send(headers: &[(&str, &str)], body: &str) -> Answer {
    let header = |name: &str| headers.iter().find(|h| h.0.eq_ignore_ascii_case(name)).map(|h| h.1.to_string());
    answer(header, body.as_bytes(), &shown(), run).await
}

/// A request as the version without a handshake wants it.
fn modern(method: &str, params: Value) -> Value {
    let mut params = params;
    params["_meta"] = json!({ VERSION: MODERN, CAPABILITIES: {} });
    json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": params })
}
fn classic(method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": params })
}

async fn ask_modern(method: &str, params: Value) -> Answer {
    let name = params["name"].as_str().unwrap_or("").to_string();
    let headers = [("mcp-protocol-version", MODERN), ("mcp-method", method), ("mcp-name", name.as_str())];
    send(&headers, &modern(method, params).to_string()).await
}
async fn ask_classic(method: &str, params: Value) -> Answer {
    send(&[("MCP-Protocol-Version", CLASSIC[0])], &classic(method, params).to_string()).await
}

/// Status and code of an error, and whether it names the request.
fn fault(a: &Answer) -> (u16, i64, bool) {
    let body = a.body.as_ref().unwrap();
    assert!(!body["error"]["message"].as_str().unwrap().is_empty() && body["jsonrpc"] == "2.0", "{body}");
    assert!(body.get("result").is_none() && body.get("id").is_none_or(|id| !id.is_null()), "{body}");
    (a.status, body["error"]["code"].as_i64().unwrap(), body["id"] == 7)
}
fn result(a: &Answer) -> &Value {
    let body = a.body.as_ref().unwrap();
    assert!(a.status == 200 && body["id"] == 7 && body["jsonrpc"] == "2.0" && body.get("error").is_none(), "{a:?}");
    &body["result"]
}

#[tokio::test]
async fn the_version_without_a_handshake() {
    let a = ask_modern("server/discover", json!({})).await;
    let r = result(&a);
    assert_eq!(r["supportedVersions"], json!([MODERN, "2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"]));
    assert_eq!((&r["capabilities"], &r["instructions"]), (&json!({ "tools": {} }), &json!("Ask for tea.")));
    let me = json!({ SERVER: { "name": "app", "title": "The App", "version": "1.2.3" } });
    let a = ask_modern("tools/list", json!({})).await;
    let list = result(&a);
    for r in [r, list] {
        assert_eq!((&r["resultType"], &r["_meta"]), (&json!("complete"), &me));
        assert_eq!((&r["ttlMs"], &r["cacheScope"]), (&json!(60_000), &json!("private")), "the list belongs to one key");
    }
    let brew = &list["tools"][0];
    assert_eq!(
        (&brew["name"], &brew["title"], &brew["description"]),
        (&json!("brew"), &json!("Brew tea"), &json!("Makes tea."))
    );
    assert_eq!(brew["inputSchema"]["required"], json!(["cups"]));
    assert_eq!(brew["annotations"], json!({ "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false }));
    assert_eq!(list["tools"][1]["annotations"]["destructiveHint"], false);

    let a = ask_modern("tools/call", json!({ "name": "brew", "arguments": { "cups": 2 } })).await;
    let r = result(&a);
    assert_eq!(
        (&r["content"], &r["isError"]),
        (&json!([{ "type": "text", "text": "brew {\"cups\":2}" }]), &json!(false))
    );
    assert_eq!((&r["resultType"], &r["_meta"]), (&json!("complete"), &me));
    // Without arguments it is an empty list of them.
    let a = ask_modern("tools/call", json!({ "name": "look" })).await;
    assert_eq!(result(&a)["content"][0]["text"], "look {}");

    // What there was before is not there any more, and the status says so.
    for method in ["initialize", "ping", "resources/list", "prompts/list", "logging/setLevel"] {
        assert_eq!(fault(&ask_modern(method, json!({})).await), (404, -32601, true), "{method}");
    }
}

#[tokio::test]
async fn the_headers_have_to_say_what_the_message_says() {
    let call = json!({ "name": "brew", "arguments": { "cups": 1 } });
    let body = modern("tools/call", call.clone()).to_string();
    let (v, m, n) = (("MCP-Protocol-Version", MODERN), ("Mcp-Method", "tools/call"), ("Mcp-Name", "brew"));
    assert_eq!(send(&[v, m, n], &body).await.status, 200);
    let wrong = [
        vec![m, n],
        vec![("MCP-Protocol-Version", "2025-11-25"), m, n],
        vec![v, n],
        vec![v, ("Mcp-Method", "tools/list"), n],
        vec![v, m],
        vec![v, m, ("Mcp-Name", "look")],
    ];
    for headers in wrong {
        assert_eq!(fault(&send(&headers, &body).await), (400, -32020, true), "{headers:?}");
    }
    // A name can come in Base64, with a mark around it.
    let name = format!("=?base64?{}?=", BASE64_STANDARD.encode("brew"));
    assert_eq!(send(&[v, m, ("Mcp-Name", &name)], &body).await.status, 200);

    // A version that nobody here knows. The answer says which ones there are.
    let mut other = modern("tools/list", json!({}));
    other["params"]["_meta"][VERSION] = "2031-01-01".into();
    let a = send(&[("MCP-Protocol-Version", "2031-01-01"), ("Mcp-Method", "tools/list")], &other.to_string()).await;
    assert_eq!(fault(&a), (400, -32022, true));
    let data = &a.body.unwrap()["error"]["data"];
    assert_eq!((&data["requested"], &data["supported"][0]), (&json!("2031-01-01"), &json!(MODERN)));

    // What every request has to say about itself.
    let list = [v, ("Mcp-Method", "tools/list")];
    let mut bare = modern("tools/list", json!({}));
    bare["params"]["_meta"].as_object_mut().unwrap().shift_remove(CAPABILITIES);
    assert_eq!(fault(&send(&list, &bare.to_string()).await), (400, -32602, true));
    bare["params"].as_object_mut().unwrap().shift_remove("_meta");
    assert_eq!(fault(&send(&list, &bare.to_string()).await), (400, -32602, true));
    let bare = classic("server/discover", json!({})).to_string();
    assert_eq!(fault(&send(&[], &bare).await), (400, -32602, true));
}

#[tokio::test]
async fn the_older_versions_with_a_handshake() {
    let greeting =
        |v: &str| classic("initialize", json!({ "protocolVersion": v, "capabilities": {}, "clientInfo": {} }));
    for (asked, answered) in [
        ("2025-11-25", "2025-11-25"),
        ("2024-11-05", "2024-11-05"),
        ("2019-01-01", "2025-11-25"),
        (MODERN, "2025-11-25"),
    ] {
        let a = send(&[], &greeting(asked).to_string()).await;
        let r = result(&a);
        assert_eq!((&r["protocolVersion"], &r["instructions"]), (&json!(answered), &json!("Ask for tea.")));
        assert_eq!((&r["serverInfo"]["title"], &r["capabilities"]), (&json!("The App"), &json!({ "tools": {} })));
        assert!(r.get("resultType").is_none() && r.get("_meta").is_none(), "these words are not known there");
    }
    // They agree on a version with these words, whatever a header says.
    let odd = send(&[("MCP-Protocol-Version", "2031-01-01")], &greeting("2025-11-25").to_string()).await;
    assert_eq!(result(&odd)["protocolVersion"], "2025-11-25");
    let news = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }).to_string();
    let reply = json!({ "jsonrpc": "2.0", "id": 3, "result": {} }).to_string();
    for text in [news, reply] {
        assert_eq!(send(&[("MCP-Protocol-Version", "2025-06-18")], &text).await, Answer { status: 202, body: None });
    }
    assert_eq!(result(&ask_classic("ping", json!({})).await), &json!({}));
    let a = ask_classic("tools/list", json!({})).await;
    assert!(result(&a)["tools"].as_array().unwrap().len() == 2 && result(&a).get("ttlMs").is_none());
    let a = ask_classic("tools/call", json!({ "name": "look", "arguments": { "at": "tea" } })).await;
    assert_eq!(result(&a)["content"][0]["text"], "look {\"at\":\"tea\"}");
    // With this status a client would think that it was forgotten.
    assert_eq!(fault(&ask_classic("resources/list", json!({})).await), (200, -32601, true));
    // Whoever names no version speaks an old one.
    assert_eq!(result(&send(&[], &classic("ping", json!({})).to_string()).await), &json!({}));
    let a = send(&[("MCP-Protocol-Version", "2020-01-01")], &classic("ping", json!({})).to_string()).await;
    assert_eq!(fault(&a), (400, -32022, true));
    // Some name their version in the message as well.
    let mut named = classic("tools/list", json!({}));
    named["params"]["_meta"] = json!({ VERSION: "2025-06-18" });
    assert!(result(&send(&[("MCP-Protocol-Version", "2025-06-18")], &named.to_string()).await)["tools"].is_array());
}

#[tokio::test]
async fn several_messages_at_once_only_where_that_was_allowed() {
    let call = |id: u32, cups: u32| json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": "brew", "arguments": { "cups": cups } } });
    let news = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    let all = json!([call(1, 1), news, call(2, 2), { "jsonrpc": "2.0", "id": 3, "method": "nothing" }]).to_string();
    for headers in [vec![], vec![("MCP-Protocol-Version", "2025-03-26")]] {
        let a = send(&headers, &all).await;
        let body = a.body.unwrap();
        let ids: Vec<&Value> = body.as_array().unwrap().iter().map(|b| &b["id"]).collect();
        assert_eq!((a.status, ids), (200, vec![&json!(1), &json!(2), &json!(3)]));
        assert_eq!(body[1]["result"]["content"][0]["text"], "brew {\"cups\":2}");
        assert_eq!(body[2]["error"]["code"], -32601);
    }
    assert_eq!(send(&[], &json!([news]).to_string()).await, Answer { status: 202, body: None });
    for (version, body) in [("2025-06-18", all.as_str()), (MODERN, all.as_str()), ("2025-03-26", "[]")] {
        assert_eq!(fault(&send(&[("MCP-Protocol-Version", version)], body).await), (400, -32600, false), "{version}");
    }
}

#[tokio::test]
async fn what_a_model_can_put_right_comes_as_the_answer_of_the_tool() {
    for (args, words) in [
        (json!({}), "cups"),
        (json!({ "cups": "many" }), "cups"),
        (json!({ "cups": 1, "milk": true }), "milk"),
        (json!({ "cups": 0 }), "No tea without a cup."),
    ] {
        let a = ask_modern("tools/call", json!({ "name": "brew", "arguments": args })).await;
        let r = result(&a);
        assert!(r["isError"] == true && r["content"][0]["text"].as_str().unwrap().contains(words), "{args}: {r}");
    }
    // Small slips are put right here.
    let a = ask_modern("tools/call", json!({ "name": "brew", "arguments": { "cups": "2", "tea": null } })).await;
    assert_eq!(result(&a)["content"][0]["text"], "brew {\"cups\":2}");
    let a = ask_modern("tools/call", json!({ "name": "bake", "arguments": {} })).await;
    assert_eq!(fault(&a), (200, -32602, true));
    assert!(a.body.unwrap()["error"]["message"].as_str().unwrap().contains("There are: brew, look."));
    let a = ask_modern("tools/list", json!({ "cursor": "2" })).await;
    assert_eq!(fault(&a), (200, -32602, true));
}

#[tokio::test]
async fn what_is_no_message_is_refused() {
    let bad = |v: Value| v.to_string();
    for (text, code) in [
        ("{\"jsonrpc\": \"2.0\", ".to_string(), -32700),
        (String::new(), -32700),
        (bad(json!("hello")), -32600),
        (bad(json!({ "id": 7, "method": "ping" })), -32600),
        (bad(json!({ "jsonrpc": "1.0", "id": 7, "method": "ping" })), -32600),
        (bad(json!({ "jsonrpc": "2.0", "id": 7 })), -32600),
        (bad(json!({ "jsonrpc": "2.0", "id": null, "method": "ping" })), -32600),
        (bad(json!({ "jsonrpc": "2.0", "id": 1.5, "method": "ping" })), -32600),
        (bad(json!({ "jsonrpc": "2.0", "id": { "a": 1 }, "method": "ping" })), -32600),
    ] {
        assert_eq!(fault(&send(&[], &text).await), (400, code, false), "{text}");
    }
    // A text is as good an id as a number, and it comes back as it was.
    let a = send(&[], &bad(json!({ "jsonrpc": "2.0", "id": "seven", "method": "ping" }))).await;
    assert_eq!(a.body.unwrap()["id"], "seven");
    let no = refusal("Send a key.");
    assert_eq!((&no["error"]["message"], no.get("id")), (&json!("Send a key."), None));
}

/// The app's own client on the other side, over a real line, in both kinds of versions.
#[tokio::test]
async fn the_apps_own_client_gets_along_with_it() {
    for old in [false, true] {
        let seen: std::sync::Arc<Mutex<Vec<String>>> = std::sync::Arc::default();
        let heard = seen.clone();
        let receive = post(async move |headers: HeaderMap, body: Bytes| {
            let message: Value = serde_json::from_slice(&body).unwrap();
            let method = message["method"].as_str().unwrap_or("").to_string();
            heard.lock().unwrap().push(method.clone());
            // A server that only knows the older versions has never heard of this question.
            if old && method == "server/discover" {
                return (StatusCode::BAD_REQUEST, Json(json!({ "error": "no session" })));
            }
            let header = |name: &str| headers.get(name).and_then(|v| v.to_str().ok()).map(str::to_string);
            let a = answer(header, &body, &shown(), run).await;
            (StatusCode::from_u16(a.status).unwrap(), Json(a.body.unwrap_or(Value::Null)))
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap()).parse().unwrap();
        tokio::spawn(axum::serve(listener, Router::new().route("/mcp", receive)).into_future());
        let me = Me { name: "tester".into(), title: String::new(), version: "1".into() };
        let limit = Duration::from_secs(5);
        let peer = Peer::connect(Target::Web { url, headers: vec![] }, me, limit, "").await.unwrap();
        let hello = peer.hello();
        assert_eq!((hello.name.as_str(), hello.protocol.as_str()), ("The App", if old { CLASSIC[0] } else { MODERN }));
        let tools = peer.tools(limit).await.unwrap().tools;
        assert_eq!(tools.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["brew", "look"]);
        assert!(tools[1].read_only && !tools[0].read_only);
        let stop = CancellationToken::new();
        let reply = peer.call(&tools[0], &json!({ "cups": 3 }), &stop, limit).await.unwrap();
        assert_eq!((reply.blocks, reply.is_error), (vec![crate::Block::Text("brew {\"cups\":3}".into())], false));
        assert!(peer.call(&tools[0], &json!({ "cups": 0 }), &stop, limit).await.unwrap().is_error);
        assert_eq!(seen.lock().unwrap().contains(&"initialize".to_string()), old);
    }
}
