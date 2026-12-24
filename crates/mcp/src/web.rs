//! A server behind a web address: every message is a POST, and the answer is JSON or a stream of events.

use crate::{Fault, LONGEST, MODERN, Message, Result, Style, answer_to, read_message, refusal, safe_header};
use providers::is_near;
use providers::sse::SseParser;
use reqwest::header::{ACCEPT, CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue};
use reqwest::{Client, Response, StatusCode, Url};
use serde_json::{Value, json};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::time::Duration;

pub struct Web {
    client: Client,
    url: Url,
    headers: HeaderMap,
    session: Mutex<Option<String>>,
    /// The server has forgotten the session, so there has to be a new handshake.
    lost: AtomicBool,
    changed: AtomicBool,
    next: AtomicI64,
}

fn reason(e: &reqwest::Error) -> String {
    let mut last = e.to_string();
    let mut source = std::error::Error::source(e);
    while let Some(s) = source {
        last = s.to_string();
        source = s.source();
    }
    last
}

fn down(e: reqwest::Error) -> Fault {
    if e.is_timeout() { Fault::Timeout } else { Fault::Down(format!("The server cannot be reached: {}", reason(&e))) }
}

impl Web {
    pub fn new(url: Url, headers: &[(String, String)], user_agent: &str) -> Result<Self> {
        let mut map = HeaderMap::new();
        for (name, value) in headers {
            let odd = || Fault::Odd(format!("The header \"{name}\" cannot be sent."));
            let mut value = HeaderValue::from_str(value.trim()).map_err(|_| odd())?;
            value.set_sensitive(true);
            map.insert(HeaderName::from_bytes(name.as_bytes()).map_err(|_| odd())?, value);
        }
        // A proxy would look for a server on this computer on its own side.
        let client = if is_near(url.as_str()) { Client::builder().no_proxy() } else { Client::builder() }
            .user_agent(user_agent)
            // A redirect could carry the token to somebody else.
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(15))
            .referer(false)
            .build()
            .map_err(|e| Fault::Odd(reason(&e)))?;
        Ok(Self {
            client,
            url,
            headers: map,
            session: Mutex::default(),
            lost: AtomicBool::new(false),
            changed: AtomicBool::new(false),
            next: AtomicI64::new(1),
        })
    }

    pub fn alive(&self) -> bool {
        !self.lost.load(Ordering::Relaxed)
    }
    pub fn changed(&self) -> bool {
        self.changed.load(Ordering::Relaxed)
    }

    fn session(&self) -> Option<String> {
        self.session.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    async fn post(&self, body: &Value, style: &Style, extra: &[(String, String)]) -> Result<Response> {
        let mut request = self
            .client
            .post(self.url.clone())
            .headers(self.headers.clone())
            .header(ACCEPT, "application/json, text/event-stream")
            .header(CONTENT_TYPE, "application/json");
        match style {
            Style::Modern => {
                request = request.header("MCP-Protocol-Version", MODERN);
                if let Some(method) = body["method"].as_str() {
                    request = request.header("Mcp-Method", method);
                }
                if let Some(name) = body["params"]["name"].as_str() {
                    request = request.header("Mcp-Name", safe_header(name));
                }
            }
            // Before the handshake there is no version to name.
            Style::Classic(version) if body["method"] != "initialize" => {
                request = request.header("MCP-Protocol-Version", version);
                if let Some(id) = self.session() {
                    request = request.header("Mcp-Session-Id", id);
                }
            }
            Style::Classic(_) => {}
        }
        for (name, value) in extra {
            request = request.header(name, value);
        }
        request.body(body.to_string()).send().await.map_err(down)
    }

    pub async fn tell(&self, method: &str, params: Value, style: &Style) -> Result<()> {
        let body = json!({ "jsonrpc": "2.0", "method": method, "params": params });
        let answer = self.post(&body, style, &[]).await?;
        if answer.status().is_success() { Ok(()) } else { Err(self.trouble(answer).await) }
    }

    pub async fn ask(&self, method: &str, params: Value, style: &Style, extra: &[(String, String)]) -> Result<Value> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let body = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        let answer = self.post(&body, style, extra).await?;
        if !answer.status().is_success() {
            return Err(self.trouble(answer).await);
        }
        if method == "initialize" {
            let given = answer.headers().get("mcp-session-id").and_then(|v| v.to_str().ok()).map(str::to_string);
            *self.session.lock().unwrap_or_else(|e| e.into_inner()) = given;
        }
        let kind = answer.headers().get(CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
        if kind.starts_with("text/event-stream") {
            return self.stream(answer, id, style).await;
        }
        let text = read(answer).await?;
        let v: Value = serde_json::from_slice(&text)
            .map_err(|_| Fault::Odd("This address does not answer like a tool server.".into()))?;
        let all = if let Value::Array(all) = v { all } else { vec![v] };
        for one in all {
            if let Message::Answer { id: given, result } = read_message(one)
                && given == id
            {
                return result;
            }
        }
        Err(Fault::Odd("The server answered something else than what it was asked.".into()))
    }

    async fn stream(&self, mut answer: Response, id: i64, style: &Style) -> Result<Value> {
        let mut parser = SseParser::default();
        let mut total = 0;
        loop {
            let piece = answer.chunk().await.map_err(down)?;
            let events = match &piece {
                Some(bytes) => {
                    total += bytes.len();
                    parser.push(bytes).map_err(|_| Fault::Odd("The server sent too much at once.".into()))?
                }
                None => parser.finish().into_iter().collect(),
            };
            for event in events {
                let Ok(v) = serde_json::from_str::<Value>(&event.data) else { continue };
                match read_message(v) {
                    Message::Answer { id: given, result } if given == id => return result,
                    Message::News { method, .. } if method == "notifications/tools/list_changed" => {
                        self.changed.store(true, Ordering::Relaxed);
                    }
                    Message::Question { id, method } => {
                        let _ = self.post(&answer_to(&id, &method), style, &[]).await;
                    }
                    _ => {}
                }
            }
            if piece.is_none() {
                return Err(Fault::Down("The connection ended before the answer was there.".into()));
            }
            if total > LONGEST {
                return Err(Fault::Odd("The server sent too much.".into()));
            }
        }
    }

    async fn trouble(&self, answer: Response) -> Fault {
        let status = answer.status();
        if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
            return Fault::SignIn;
        }
        if status == StatusCode::NOT_FOUND && self.session().is_some() {
            self.lost.store(true, Ordering::Relaxed);
        }
        let code = i64::from(status.as_u16());
        let text = read(answer).await.unwrap_or_default();
        if let Ok(v) = serde_json::from_slice::<Value>(&text)
            && v["error"].is_object()
        {
            return refusal(&v["error"]);
        }
        if status.is_redirection() {
            return Fault::Odd("This address leads somewhere else. Use the address it leads to.".into());
        }
        if status.is_server_error() {
            return Fault::Down(format!("The server has trouble of its own ({code})."));
        }
        Fault::Refused { code, message: format!("HTTP {code}"), data: Value::Null }
    }

    /// Lets an older server forget the session. It may refuse, and that is all right.
    pub async fn close(&self, style: &Style) {
        let (Style::Classic(version), Some(id)) = (style, self.session()) else { return };
        let request = self.client.delete(self.url.clone()).headers(self.headers.clone());
        let request = request.header("MCP-Protocol-Version", version).header("Mcp-Session-Id", id);
        let _ = tokio::time::timeout(Duration::from_secs(3), request.send()).await;
    }
}

async fn read(mut answer: Response) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    while let Some(piece) = answer.chunk().await.map_err(down)? {
        out.extend_from_slice(&piece);
        if out.len() > LONGEST {
            return Err(Fault::Odd("The server sent too much.".into()));
        }
    }
    Ok(out)
}
