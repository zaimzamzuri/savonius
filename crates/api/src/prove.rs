//! The full check of an account: does everything this app needs really work there? At most four small questions, through
//! the same gate as every other question, so that nothing can cost money. This is also the test with real providers.
//! The ordinary tests never leave this computer.

use crate::app::{App, own};
use domain::brand::VERSION;
use domain::chat::{ChatRequest, Message, ResponseFormat, ToolSpec};
use domain::error::{ErrorKind, ProviderError};
use domain::event::RunEvent;
use engine::gateway::{Answer, Order};
use engine::registry::PRACTICE;
use engine::router::Job;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The result for each account, by its id.
const KEPT: &str = "proofs";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Step {
    /// "answer", "tools" or "format".
    pub what: String,
    /// None: it could not be asked, because no free model there can do it or the allowance is used up.
    pub ok: Option<bool>,
    pub model: Option<String>,
    pub note: String,
    pub ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Proof {
    pub at: i64,
    /// The version of this app that asked.
    pub version: String,
    pub steps: Vec<Step>,
}

type Tried = Result<Answer, ProviderError>;

fn step(what: &str, tried: Tried, look: impl FnOnce(&Answer) -> (bool, String)) -> Step {
    let (ok, model, note, ms) = match tried {
        Ok(a) => {
            let (ok, note) = look(&a);
            (Some(ok), Some(a.route.name), note, Some(a.latency_ms))
        }
        Err(e) => {
            let nobody = matches!(
                e.kind,
                ErrorKind::QuotaExhausted
                    | ErrorKind::AccountNotEligible
                    | ErrorKind::UnsupportedCapability
                    | ErrorKind::ContextTooLong
            );
            let not_asked = nobody && !e.reached;
            (if not_asked { None } else { Some(false) }, None, e.message, None)
        }
    };
    Step { what: what.into(), ok, model, note, ms }
}

/// The start of what it said, for a person to look at.
fn quoted(a: &Answer) -> String {
    let text = a.response.message.text();
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = words.chars().take(80).collect();
    if short.is_empty() { "It answered nothing.".into() } else { format!("It answered: \u{201c}{short}\u{201d}") }
}

/// Only letters and digits, so that "7,773." is 7773.
fn bare(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase()
}

impl App {
    /// A question that only this account may answer. A rationed model is not spent on it, unless there is nothing else.
    pub(crate) fn small_job(&self, account_id: &str, request: &ChatRequest) -> Result<Job, ProviderError> {
        let views = self.desk.registry.routes(engine::registry::Which::NotPaid).map_err(own)?;
        let only: Vec<String> =
            views.into_iter().map(|v| v.route).filter(|r| r.account_id == account_id).map(|r| r.id).collect();
        if only.is_empty() {
            return Err(ProviderError::not_sent(
                ErrorKind::ModelNotFound,
                "No free model is known for this account yet. Refresh its models first.",
            ));
        }
        let mut job = Job { only, background: true, ..Job::of(request, domain::task::Mode::Instant) };
        job.background = !self.desk.router.decide(request, &job).map_err(own)?.candidates.is_empty();
        Ok(job)
    }

    pub async fn prove(self: &Arc<Self>, account_id: &str) -> Result<Proof, ProviderError> {
        if account_id == PRACTICE {
            let why = "Practice answers are made on this computer. There is nothing to check.";
            return Err(ProviderError::not_sent(ErrorKind::InvalidRequest, why));
        }
        self.refresh(account_id).await?;
        let steps = vec![
            self.answers(account_id).await,
            self.uses_a_tool(account_id).await,
            self.keeps_a_format(account_id).await,
        ];
        let proof = Proof { at: self.desk.clock.now(), version: VERSION.into(), steps };
        let registry = &self.desk.registry;
        if proof.steps.iter().any(|s| s.ok == Some(true)) {
            registry.set_account_status(account_id, "WORKING", None).map_err(own)?;
        }
        let mut all = self.proofs()?;
        let there = registry.accounts().map_err(own)?;
        all.retain(|id, _| there.iter().any(|a| a.id == *id));
        all.insert(account_id.into(), proof.clone());
        self.desk.db.set_setting(KEPT, &all).map_err(own)?;
        self.desk.hub.changed("providers");
        Ok(proof)
    }

    pub fn proofs(&self) -> Result<HashMap<String, Proof>, ProviderError> {
        Ok(self.desk.db.setting(KEPT).map_err(own)?.unwrap_or_default())
    }

    async fn answers(self: &Arc<Self>, account_id: &str) -> Step {
        let question = "Write the numbers from 1 to 20 with a comma and a space between them, and nothing else.";
        let request = ChatRequest { messages: vec![Message::user(question)], ..small() };
        let pieces = Arc::new(AtomicUsize::new(0));
        let tried = match self.small_job(account_id, &request) {
            Ok(job) => {
                let count = pieces.clone();
                self.ask_and_watch(Order::new(request, job, "test"), move |e| {
                    if matches!(e, RunEvent::TextDelta { .. }) {
                        count.fetch_add(1, Ordering::Relaxed);
                    }
                })
                .await
            }
            Err(e) => Err(e),
        };
        step("answer", tried, |a| {
            if !bare(&a.response.message.text()).contains("1234567891011121314151617181920") {
                return (false, quoted(a));
            }
            let flow = match pieces.load(Ordering::Relaxed) {
                0 | 1 => "The answer came in one piece.".to_string(),
                n => format!("The answer came in {n} pieces, the first after {} ms.", a.first_token_ms.unwrap_or(0)),
            };
            let counts = if a.response.usage.is_known() {
                "The provider says how many tokens it took."
            } else {
                "The provider does not say how many tokens it took, so the app counts on the safe side."
            };
            (true, format!("{flow} {counts}"))
        })
    }

    /// There and back: the model asks for the tool, gets the result, and has to use it.
    async fn uses_a_tool(self: &Arc<Self>, account_id: &str) -> Step {
        let number = json!({ "type": "integer" });
        let add = ToolSpec {
            name: "add".into(),
            description: "Adds two whole numbers.".into(),
            parameters: json!({ "type": "object", "properties": { "a": number, "b": number }, "required": ["a", "b"] }),
        };
        let question = Message::user("Add 4817 and 2956 with the tool, then tell me the sum.");
        let mut request = ChatRequest { messages: vec![question], tools: vec![add], ..small() };
        let first = match self.small_job(account_id, &request) {
            Ok(job) => self.ask(Order::new(request.clone(), job, "test")).await,
            Err(e) => Err(e),
        };
        let asked = match first {
            Ok(a) => a,
            Err(e) => return step("tools", Err(e), |_| (false, String::new())),
        };
        let calls = asked.response.message.tool_calls.clone();
        let right = |arguments: &str| {
            let v: Value = serde_json::from_str(arguments).unwrap_or_default();
            [&v["a"], &v["b"]].iter().filter_map(|n| n.as_i64()).sum::<i64>() == 4817 + 2956
        };
        if !calls.iter().any(|c| c.name == "add" && right(&c.arguments)) {
            let why = match calls.first() {
                Some(c) => format!("It called {} with {}.", c.name, c.arguments),
                None => format!("It did not ask for the tool. {}", quoted(&asked)),
            };
            return step("tools", Ok(asked), |_| (false, why));
        }
        request.messages.push(asked.response.message.clone());
        request.messages.extend(calls.iter().map(|c| Message::tool(c, "7773")));
        // The same model, because only it can go on from there.
        let job = Job { only: vec![asked.route.id.clone()], ..Job::of(&request, domain::task::Mode::Instant) };
        let mut done = step("tools", self.ask(Order::new(request, job, "test")).await, |a| {
            let good = bare(&a.response.message.text()).contains("7773");
            (good, if good { "It asked for a tool, got the result and used it.".into() } else { quoted(a) })
        });
        done.model.get_or_insert(asked.route.name);
        done.ms = done.ms.map(|ms| ms + asked.latency_ms);
        done
    }

    async fn keeps_a_format(self: &Arc<Self>, account_id: &str) -> Step {
        let text = json!({ "type": "string" });
        let schema = json!({ "type": "object", "properties": { "city": text, "country": text }, "required": ["city", "country"], "additionalProperties": false });
        let request = ChatRequest {
            messages: vec![Message::user(
                "Which country is Lisbon the capital of? Give the city and the country as JSON.",
            )],
            response_format: Some(ResponseFormat::Schema { name: "capital".into(), schema }),
            ..small()
        };
        let tried = match self.small_job(account_id, &request) {
            Ok(job) => self.ask(Order::new(request, job, "test")).await,
            Err(e) => Err(e),
        };
        step("format", tried, |a| {
            let v: Value = serde_json::from_str(a.response.message.text().trim()).unwrap_or_default();
            let good = v["city"].is_string() && v["country"].as_str().is_some_and(|c| c.contains("Portugal"));
            (good, if good { "It kept to the format it was given.".into() } else { quoted(a) })
        })
    }
}

/// Room enough for a model that thinks before it answers.
fn small() -> ChatRequest {
    ChatRequest { max_output_tokens: Some(1_024), ..Default::default() }
}
