//! The way to the engine. If the app is open, the command line uses it. Otherwise it starts the engine for itself.

use api::app::{Plain, where_open};
use api::{App, StartError};
use reqwest::{Client, Method, Response};
use serde_json::Value;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

pub struct Engine {
    address: String,
    token: String,
    http: Client,
    own: Option<Arc<App>>,
}

/// Takes out the signs that give orders to a terminal. What models, pages and providers say ends up there, and with such
/// signs it could write over what stands there and so change what a question seems to ask.
fn calm(value: Value) -> Value {
    let clean = |text: String| text.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect::<String>();
    match value {
        Value::String(text) => clean(text).into(),
        Value::Array(list) => list.into_iter().map(calm).collect(),
        Value::Object(map) => map.into_iter().map(|(name, v)| (clean(name), calm(v))).collect(),
        other => other,
    }
}

/// Events as they arrive.
pub struct Events {
    response: Response,
    text: Vec<u8>,
}

impl Engine {
    fn at(address: String, token: String, own: Option<Arc<App>>) -> Result<Self, String> {
        // The engine is on this computer. A proxy could not reach it, and would see the token.
        let http = Client::builder().no_proxy().build().map_err(|e| e.to_string())?;
        Ok(Self { address, token, http, own })
    }

    /// The app that has this data open, if there is one and it answers.
    pub async fn open(data: &Path) -> Result<Option<Self>, String> {
        let Some((address, token)) = where_open(data) else { return Ok(None) };
        let engine = Self::at(address, token, None)?;
        let answers = tokio::time::timeout(Duration::from_secs(5), engine.get("/state")).await;
        Ok(answers.is_ok_and(|r| r.is_ok()).then_some(engine))
    }

    pub async fn reach(data: &Path, verbose: bool) -> Result<Self, String> {
        if let Some(engine) = Self::open(data).await? {
            return Ok(engine);
        }
        let app = App::usual(data.into(), Arc::new(Plain), verbose).await.map_err(|e| match e {
            StartError::Damaged(_) => crate::backups::damaged(data, &e),
            e => e.to_string(),
        })?;
        let address = api::open(&app, Arc::new(pages::Carried), 0).await.map_err(|e| e.to_string())?;
        let address = address.split("/#").next().unwrap_or_default().to_string();
        Self::at(address, app.token.clone(), Some(app))
    }

    /// Ends an engine that was started only for this command.
    pub fn close(&self) {
        if let Some(app) = &self.own {
            app.close();
        }
    }

    async fn send(&self, method: Method, path: &str, body: Option<&Value>) -> Result<Response, String> {
        let mut request = self.http.request(method, format!("{}/api{path}", self.address)).bearer_auth(&self.token);
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request.send().await.map_err(|e| format!("The engine does not answer: {e}"))?;
        if response.status().is_success() {
            return Ok(response);
        }
        let status = response.status();
        let error = calm(response.json().await.unwrap_or_default());
        let part = |name: &str| error["error"][name].as_str().unwrap_or_default().to_string();
        let text =
            [part("message"), part("advice")].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n");
        Err(if text.is_empty() { format!("The engine answers with {status}.") } else { text })
    }

    pub async fn get(&self, path: &str) -> Result<Value, String> {
        self.send(Method::GET, path, None).await?.json().await.map(calm).map_err(|e| e.to_string())
    }
    /// Answers without a body are null.
    pub async fn post(&self, path: &str, body: &Value) -> Result<Value, String> {
        let bytes = self.send(Method::POST, path, Some(body)).await?.bytes().await.map_err(|e| e.to_string())?;
        if bytes.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&bytes).map(calm).map_err(|e| e.to_string())
    }
    pub async fn events(&self) -> Result<Events, String> {
        Ok(Events { response: self.send(Method::GET, "/events", None).await?, text: Vec::new() })
    }
}

impl Events {
    /// None: the engine is gone.
    pub async fn next(&mut self) -> Option<Value> {
        loop {
            if let Some(end) = self.text.windows(2).position(|w| w == b"\n\n") {
                let one: Vec<u8> = self.text.drain(..end + 2).collect();
                let one = String::from_utf8_lossy(&one);
                if let Some(event) = one.lines().find_map(|l| l.strip_prefix("data: "))
                    && let Ok(event) = serde_json::from_str(event)
                {
                    return Some(calm(event));
                }
                continue;
            }
            self.text.extend(self.response.chunk().await.ok()??);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn nothing_that_was_said_gives_orders_to_the_terminal() {
        let said = json!({ "text": "a\u{1b}[2J\rb\u{7}\n\tc\u{9b}1A é 🚢", "list": [{ "\u{1b}x": "\u{1b}]52;c;eA==\u{7}" }], "n": 1 });
        let calm = calm(said);
        assert_eq!(calm, json!({ "text": "a[2Jb\n\tc1A é 🚢", "list": [{ "x": "]52;c;eA==" }], "n": 1 }));
    }
}
