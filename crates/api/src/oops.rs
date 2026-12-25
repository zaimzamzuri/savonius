//! Errors as the window and other programs get them: one shape, plain words, and what to do next.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use domain::error::{ErrorKind, ProviderError};
use serde_json::json;

#[derive(Debug)]
pub struct Oops {
    pub status: StatusCode,
    pub kind: String,
    pub message: String,
    pub advice: String,
    pub retry_at: Option<i64>,
}

pub type Answer<T = Response> = Result<T, Oops>;

impl Oops {
    pub fn new(status: StatusCode, kind: &str, message: impl Into<String>) -> Self {
        Self { status, kind: kind.into(), message: message.into(), advice: String::new(), retry_at: None }
    }
    pub fn bad(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalid_request", message)
    }
    pub fn missing(what: &str) -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", what)
    }
}

/// The word an error kind is known by outside.
pub fn kind_name(kind: ErrorKind) -> String {
    serde_json::to_value(kind).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
}

pub fn status_of(kind: ErrorKind) -> StatusCode {
    match kind {
        ErrorKind::InvalidRequest | ErrorKind::ContextTooLong | ErrorKind::UnsupportedCapability => {
            StatusCode::BAD_REQUEST
        }
        ErrorKind::RateLimited | ErrorKind::QuotaExhausted => StatusCode::TOO_MANY_REQUESTS,
        ErrorKind::PaymentRequired | ErrorKind::PaidRouteBlocked => StatusCode::PAYMENT_REQUIRED,
        ErrorKind::ModelNotFound => StatusCode::NOT_FOUND,
        ErrorKind::AccountNotEligible | ErrorKind::LocalModelFailed => StatusCode::SERVICE_UNAVAILABLE,
        ErrorKind::NetworkTimeout => StatusCode::GATEWAY_TIMEOUT,
        ErrorKind::Cancelled | ErrorKind::InterventionRequired => StatusCode::CONFLICT,
        _ => StatusCode::BAD_GATEWAY,
    }
}

impl From<ProviderError> for Oops {
    fn from(e: ProviderError) -> Self {
        Self {
            status: status_of(e.kind),
            kind: kind_name(e.kind),
            message: e.message,
            advice: e.kind.advice().into(),
            retry_at: e.retry_at,
        }
    }
}

impl From<store::Error> for Oops {
    fn from(e: store::Error) -> Self {
        // The engine's own refusals are written for people. Everything else is a fault of the app or the disk.
        match e {
            store::Error::Other(message) => Self::bad(message),
            store::Error::Conflict(message) => Self::new(StatusCode::CONFLICT, "conflict", message),
            other => {
                tracing::error!("{other}");
                Self::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", other.to_string())
            }
        }
    }
}

impl From<tools::Failure> for Oops {
    fn from(e: tools::Failure) -> Self {
        use tools::FailureKind::{Cancelled, Invalid, NotFound, Refused, Timeout};
        let (status, kind) = match e.kind {
            Invalid => (StatusCode::BAD_REQUEST, "invalid_request"),
            NotFound => (StatusCode::NOT_FOUND, "not_found"),
            Refused => (StatusCode::CONFLICT, "refused"),
            Cancelled => (StatusCode::CONFLICT, "cancelled"),
            Timeout => (StatusCode::GATEWAY_TIMEOUT, "timeout"),
            _ => (StatusCode::SERVICE_UNAVAILABLE, "failed"),
        };
        Self::new(status, kind, e.message)
    }
}

impl IntoResponse for Oops {
    fn into_response(self) -> Response {
        let body = json!({ "error": { "kind": self.kind, "message": self.message, "advice": self.advice, "retry_at": self.retry_at } });
        (self.status, Json(body)).into_response()
    }
}
