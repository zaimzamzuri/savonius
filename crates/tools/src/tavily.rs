//! Tavily, a search service made for models: https://docs.tavily.com, read on 2026-12-25. Everybody gets 1,000 credits a
//! month for free, and a simple search takes one. Here is only how it is spoken to. The engine keeps the books.

use crate::web::hits;
use reqwest::header::RETRY_AFTER;
use reqwest::{Client, RequestBuilder, Response};
use serde_json::{Value, json};
use std::time::Duration;

pub const ADDRESS: &str = "https://api.tavily.com";
/// What a simple search takes.
pub const COST: f64 = 1.0;
/// It refuses longer questions.
const LONGEST: usize = 400;

pub struct Tavily {
    client: Client,
    address: String,
}

/// What it says about the user's account there.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Account {
    pub plan: String,
    /// Credits of the plan that are gone this month, whichever program used them.
    pub used: f64,
    /// Credits of the plan for a month. None: it does not say.
    pub limit: Option<f64>,
    /// What is left of a limit that the user set for this key.
    pub key_left: Option<f64>,
    /// Beyond the plan it would go on for money.
    pub charges: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Trouble {
    /// It does not know the key.
    Key,
    /// The plan, or the key's own limit, has nothing left.
    UsedUp,
    /// Too many at once. Seconds until the next one may come.
    TooFast(u64),
    /// Nothing was used, and this is why.
    Refused(String),
    /// Nobody knows whether something was used.
    Unclear(String),
}

impl Tavily {
    pub fn new(user_agent: &str, address: &str) -> Result<Self, String> {
        let client = Client::builder()
            .user_agent(user_agent)
            // The key goes to this one address and nowhere else.
            .redirect(reqwest::redirect::Policy::none())
            .https_only(address.starts_with("https://"))
            .connect_timeout(Duration::from_secs(12))
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| format!("could not start the search: {e}"))?;
        Ok(Self { client, address: address.trim_end_matches('/').to_string() })
    }

    async fn send(request: RequestBuilder, key: &str) -> Result<Value, Trouble> {
        let response = request.bearer_auth(key).send().await.map_err(|e| {
            if e.is_connect() || e.is_builder() {
                Trouble::Refused("it could not be reached. Is this computer on the internet?".into())
            } else if e.is_timeout() {
                Trouble::Unclear("it did not answer in time".into())
            } else {
                Trouble::Unclear(e.without_url().to_string())
            }
        })?;
        let status = response.status().as_u16();
        match status {
            200..300 => response.json().await.map_err(|e| Trouble::Unclear(e.without_url().to_string())),
            401 => Err(Trouble::Key),
            429 => Err(Trouble::TooFast(pause(&response))),
            432 | 433 => Err(Trouble::UsedUp),
            _ => {
                let body: Value = response.json().await.unwrap_or_default();
                let said = body.pointer("/detail/error").or(body.get("detail")).and_then(Value::as_str);
                let why = format!("it answered {status}: {}", said.unwrap_or("no reason given"));
                Err(if status < 500 { Trouble::Refused(why) } else { Trouble::Unclear(why) })
            }
        }
    }

    /// What is left. This question takes no credits, but only a few of them are answered in ten minutes.
    pub async fn account(&self, key: &str) -> Result<Account, Trouble> {
        let said = Self::send(self.client.get(format!("{}/usage", self.address)), key).await?;
        let (account, own) = (&said["account"], &said["key"]);
        let Some(used) = account["plan_usage"].as_f64() else {
            return Err(Trouble::Unclear("it does not say what is used of your plan".into()));
        };
        let own_left = own["limit"].as_f64().map(|limit| (limit - own["usage"].as_f64().unwrap_or(limit)).max(0.0));
        Ok(Account {
            plan: account["current_plan"].as_str().unwrap_or("Unknown plan").into(),
            used,
            limit: account["plan_limit"].as_f64(),
            key_left: own_left,
            charges: ["paygo_limit", "paygo_usage"].iter().any(|k| account[*k].as_f64().is_some_and(|n| n > 0.0)),
        })
    }

    /// The hits as a model reads them, and what the search took.
    pub async fn search(&self, key: &str, query: &str, most: usize) -> Result<(String, f64), Trouble> {
        let query: String = query.chars().take(LONGEST).collect();
        let body = json!({ "query": query, "max_results": most, "search_depth": "basic", "include_usage": true });
        let said = Self::send(self.client.post(format!("{}/search", self.address)).json(&body), key).await?;
        Ok((hits(&said, most, 900), said["usage"]["credits"].as_f64().unwrap_or(COST)))
    }
}

fn pause(response: &Response) -> u64 {
    let said = response.headers().get(RETRY_AFTER).and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse().ok());
    said.unwrap_or(60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::{HeaderMap, StatusCode};
    use axum::routing::{get, post};
    use axum::{Json, Router};

    async fn stand_in() -> String {
        let known = |h: &HeaderMap| h.get("authorization").is_some_and(|v| v == "Bearer tvly-good");
        let no = || (StatusCode::UNAUTHORIZED, Json(json!({ "detail": { "error": "Unauthorized" } })));
        let usage = async move |h: HeaderMap| {
            if !known(&h) {
                return no();
            }
            let account = json!({ "current_plan": "Researcher", "plan_usage": 15, "plan_limit": 1000, "paygo_usage": 0, "paygo_limit": null });
            (StatusCode::OK, Json(json!({ "key": { "usage": 15, "limit": 100 }, "account": account })))
        };
        let search = async move |h: HeaderMap, Json(body): Json<Value>| {
            if !known(&h) {
                return no();
            }
            match body["query"].as_str().unwrap() {
                "gone" => return (StatusCode::from_u16(432).unwrap(), Json(json!({ "detail": { "error": "limit" } }))),
                "bad" => return (StatusCode::BAD_REQUEST, Json(json!({ "detail": { "error": "Invalid topic." } }))),
                _ => {}
            }
            assert!(body["query"].as_str().unwrap().len() <= LONGEST && body["include_usage"] == true);
            let hit = json!({ "title": "Tea", "url": "https://tea.example/", "content": "Green\n tea.", "score": 0.9 });
            (StatusCode::OK, Json(json!({ "results": [hit], "usage": { "credits": 1 } })))
        };
        let router = Router::new().route("/usage", get(usage)).route("/search", post(search));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await });
        address
    }

    #[tokio::test]
    async fn its_answers_and_its_refusals_are_understood() {
        let t = Tavily::new("test/1", &stand_in().await).unwrap();
        let account = t.account("tvly-good").await.unwrap();
        assert_eq!((account.used, account.limit, account.key_left), (15.0, Some(1000.0), Some(85.0)));
        assert!(!account.charges && account.plan == "Researcher");
        let (text, took) = t.search("tvly-good", &"tea ".repeat(300), 5).await.unwrap();
        assert_eq!((text.as_str(), took), ("1. Tea\n   https://tea.example/\n   Green tea.\n", 1.0));
        assert_eq!(t.search("tvly-bad", "tea", 5).await, Err(Trouble::Key));
        assert_eq!(t.search("tvly-good", "gone", 5).await, Err(Trouble::UsedUp));
        assert_eq!(
            t.search("tvly-good", "bad", 5).await,
            Err(Trouble::Refused("it answered 400: Invalid topic.".into()))
        );
        let nobody = Tavily::new("test/1", "http://127.0.0.1:9").unwrap();
        assert!(matches!(nobody.search("tvly-good", "tea", 5).await, Err(Trouble::Refused(_))));
    }
}
