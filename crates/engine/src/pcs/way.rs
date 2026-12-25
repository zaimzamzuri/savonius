//! What goes between two computers: answers that come line by line, and a turn at a model over there.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::task::AbortHandle;
use tokio_util::sync::CancellationToken;
use tools::{Failure, FailureKind};

/// One line is never longer than this.
const MOST: usize = 4 * 1024 * 1024;

/// What is said while somebody waits for a model, and while they have it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnNews {
    Told(String),
    /// The model waits for a question. Under this name it is asked.
    Ready(String),
    /// There is no model, or it is gone.
    Ended(String),
}

/// Reads an answer line by line. An empty line only says that somebody is still there.
pub(super) struct Lines {
    response: reqwest::Response,
    kept: Vec<u8>,
    silence: Duration,
}

impl Lines {
    pub fn new(response: reqwest::Response, silence: Duration) -> Self {
        Self { response, kept: Vec::new(), silence }
    }

    /// Nothing: it ended, it was silent for too long, or it said something nobody here understands.
    pub async fn next<T: DeserializeOwned>(&mut self) -> Option<T> {
        loop {
            while let Some(end) = self.kept.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = self.kept.drain(..=end).collect();
                if !line.trim_ascii().is_empty() {
                    let word = serde_json::from_slice(&line);
                    return word.inspect_err(|e| tracing::warn!("another PC said something strange: {e}")).ok();
                }
            }
            if self.kept.len() > MOST {
                return None;
            }
            match tokio::time::timeout(self.silence, self.response.chunk()).await {
                Ok(Ok(Some(more))) => self.kept.extend_from_slice(&more),
                _ => return None,
            }
        }
    }
}

/// What a helper says when it cannot do something, in its own words.
pub(super) async fn complaint(response: reqwest::Response) -> Failure {
    let status = response.status();
    let body: Value = response.json().await.unwrap_or_default();
    let said = body["error"]["message"].as_str().map(str::to_string);
    let kind = match body["error"]["kind"].as_str() {
        Some("invalid_request") => FailureKind::Invalid,
        Some("not_found") => FailureKind::NotFound,
        Some("refused") => FailureKind::Refused,
        _ => FailureKind::Failed,
    };
    Failure::new(kind, said.unwrap_or_else(|| format!("The other PC answered with an error ({status}).")))
}

/// A turn at a model on another computer. The model is kept for us as long as this lives.
pub struct Turn {
    pub address: String,
    pub key: String,
    /// It is over, and nobody here wanted that.
    over: CancellationToken,
    why: Arc<OnceLock<String>>,
    listens: AbortHandle,
}

impl Turn {
    pub(super) fn new(address: String, key: String, name: String, mut news: Lines) -> Self {
        let (over, why) = (CancellationToken::new(), Arc::new(OnceLock::new()));
        let (ends, says) = (over.clone(), why.clone());
        let task = tokio::spawn(async move {
            loop {
                match news.next::<TurnNews>().await {
                    Some(TurnNews::Ended(why)) => {
                        let _ = says.set(format!("{name}: {why}"));
                        break;
                    }
                    Some(_) => {}
                    None => {
                        let _ = says.set(format!("{name} was gone in the middle of the answer."));
                        break;
                    }
                }
            }
            ends.cancel();
        });
        Self { address, key, over, why, listens: task.abort_handle() }
    }

    /// Waits until the other computer or the model there is gone, and says why.
    pub async fn end(&self) -> String {
        self.over.cancelled().await;
        self.why.get().cloned().unwrap_or_default()
    }

    /// Why it is gone in the middle of an answer, if it is.
    pub async fn why_it_ended(&self) -> Option<String> {
        tokio::time::timeout(Duration::from_secs(2), self.end()).await.ok()
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.listens.abort();
    }
}
