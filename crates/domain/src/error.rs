//! Every provider fails in its own words. Here they all become one short list the rest of the app can act on.

use crate::quota::{Metric, Window};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    AuthenticationFailed,
    AccountNotEligible,
    PaymentRequired,
    PaidRouteBlocked,
    RateLimited,
    QuotaExhausted,
    ContextTooLong,
    UnsupportedCapability,
    InvalidRequest,
    ModelNotFound,
    ProviderUnavailable,
    NetworkTimeout,
    StreamInterrupted,
    InvalidToolCall,
    /// It was reached and paid attention, but nothing came out.
    EmptyAnswer,
    /// A model on this computer could not be loaded into memory.
    LocalModelFailed,
    /// Only the user can do the next step: the question goes to a website by hand.
    InterventionRequired,
    Refused,
    Cancelled,
    UnknownProviderError,
}

impl ErrorKind {
    /// Worth asking another provider? Not when the request itself is wrong or the user stopped it.
    pub fn try_elsewhere(self) -> bool {
        !matches!(self, Self::InvalidRequest | Self::Cancelled | Self::Refused | Self::InterventionRequired)
    }
    /// Worth asking the same endpoint again after a short pause?
    pub fn try_again(self) -> bool {
        matches!(self, Self::ProviderUnavailable | Self::NetworkTimeout | Self::StreamInterrupted)
    }
    /// Does it say something about the endpoint's health (as opposed to its quota or our request)?
    pub fn is_outage(self) -> bool {
        matches!(
            self,
            Self::ProviderUnavailable
                | Self::NetworkTimeout
                | Self::StreamInterrupted
                | Self::EmptyAnswer
                | Self::LocalModelFailed
                | Self::UnknownProviderError
        )
    }
    /// What the user can do about it, in plain words.
    pub fn advice(self) -> &'static str {
        match self {
            Self::AuthenticationFailed => "The provider refused the API key. Paste a new key on the Providers page.",
            Self::AccountNotEligible => "This account does not have the free access this model needs yet.",
            Self::PaymentRequired => "The provider asked for payment. Nothing was sent again; the route is paused.",
            Self::PaidRouteBlocked => "This would have cost money, so it was not sent.",
            Self::RateLimited => "Too many requests for now. The app waits and tries again by itself.",
            Self::QuotaExhausted => "The free allowance is used up. It comes back at the time shown.",
            Self::ContextTooLong => "The conversation is too long for this model.",
            Self::UnsupportedCapability => "This model cannot do what the request needs.",
            Self::InvalidRequest => "The provider did not accept the request.",
            Self::ModelNotFound => "The provider no longer has this model.",
            Self::ProviderUnavailable => "The provider has a problem right now.",
            Self::NetworkTimeout => "The provider did not answer in time. Check your internet connection.",
            Self::StreamInterrupted => "The answer was cut off half way.",
            Self::InvalidToolCall => "The model asked for a tool in a way that cannot be run.",
            Self::EmptyAnswer => "The model wrote nothing. Ask again, or choose another model.",
            Self::LocalModelFailed => "The model on your own computer did not start. The page My PCs says more.",
            Self::InterventionRequired => {
                "Take the text to the website yourself and bring the answer back. The app never does that by itself."
            }
            Self::Refused => "The model or the provider declined to answer this.",
            Self::Cancelled => "Stopped.",
            Self::UnknownProviderError => "The provider reported an error this app does not know.",
        }
    }
}

/// Which allowance ran out, as far as the provider said.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LimitHint {
    pub metric: Option<Metric>,
    pub window: Option<Window>,
}

#[derive(Debug, Clone, thiserror::Error, Serialize, Deserialize)]
#[error("{message}")]
pub struct ProviderError {
    pub kind: ErrorKind,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    /// When the provider says it is worth asking again (UTC milliseconds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<LimitHint>,
    /// False only when the request surely never reached the provider, so it cannot have used any allowance.
    #[serde(default = "yes")]
    pub reached: bool,
}

fn yes() -> bool {
    true
}

impl ProviderError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into(), status: None, retry_at: None, limit: None, reached: true }
    }
    pub fn not_sent(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self { reached: false, ..Self::new(kind, message) }
    }
}
