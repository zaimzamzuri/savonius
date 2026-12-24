//! What happens while a model answers, in one vocabulary. The window shows these and never a provider's raw reply.

use crate::chat::{Finish, Usage};
use crate::error::ErrorKind;
use crate::quota::QuotaReport;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A sign that a request that had to be free was not, or that the next one may not be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    pub why: String,
    /// It speaks of the whole account, not only of this model.
    pub account: bool,
}

/// What an adapter reads out of one provider's stream.
#[derive(Debug, Clone, PartialEq)]
pub enum ProviderEvent {
    /// The provider accepted the request. Carries the allowance it reported in its headers,
    /// and a warning if a header says that the request was charged for.
    Accepted {
        report: QuotaReport,
        alarm: Option<Alert>,
    },
    /// The model the provider says is answering.
    Model(String),
    Text(String),
    /// The model is thinking. The words are counted, not kept.
    Thinking {
        chars: usize,
    },
    ToolStart {
        index: usize,
        id: String,
        name: String,
    },
    ToolArguments {
        index: usize,
        delta: String,
    },
    /// Provider fields that have to go back with this message in the same session.
    Continuation(Value),
    Usage(Usage),
    Finish(Finish),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RunEvent {
    RunStarted {
        mode: String,
        objective: String,
    },
    PlanReady {
        tasks: usize,
    },
    TaskChanged {
        status: String,
        title: String,
    },
    RouteSelected {
        route_id: String,
        provider: String,
        model: String,
        why: String,
    },
    RouteFailed {
        route_id: String,
        kind: ErrorKind,
        message: String,
    },
    MessageStarted {
        message_id: String,
    },
    TextDelta {
        text: String,
    },
    Thinking {
        chars: usize,
    },
    ToolCallStarted {
        call_id: String,
        name: String,
    },
    ToolArgumentDelta {
        call_id: String,
        delta: String,
    },
    ToolCallCompleted {
        call_id: String,
        name: String,
        arguments: String,
    },
    ToolExecutionStarted {
        execution_id: String,
        call_id: String,
        name: String,
        summary: String,
    },
    ToolExecutionCompleted {
        execution_id: String,
        call_id: String,
        name: String,
        status: String,
        summary: String,
        duration_ms: i64,
    },
    ApprovalRequested {
        approval_id: String,
        execution_id: String,
        name: String,
        summary: String,
    },
    ApprovalResolved {
        approval_id: String,
        state: String,
    },
    /// A file was made or changed, or something large was put aside.
    ArtifactAdded {
        artifact_id: String,
        name: String,
    },
    Waiting {
        reason: String,
        until: Option<i64>,
    },
    /// A model on this computer is on its way into memory. Empty: it is ready.
    Loading {
        reason: String,
    },
    UsageReported {
        usage: Usage,
    },
    Warning {
        code: String,
        message: String,
    },
    Error {
        kind: ErrorKind,
        message: String,
        advice: String,
    },
    MessageCompleted {
        message_id: String,
        finish: Finish,
    },
    RunCompleted {
        status: String,
    },
    RunCancelled {},
    /// Paused, going on, or waiting until an allowance is back.
    RunChanged {
        status: String,
        note: String,
        until: Option<i64>,
    },
    /// Something outside of a run is different now, such as "providers" or "conversations". Belongs to no run.
    Changed {
        what: String,
    },
}

impl RunEvent {
    /// The single words of an answer. They pass by and are not written down: the finished message is.
    pub fn passes_by(&self) -> bool {
        matches!(
            self,
            Self::TextDelta { .. } | Self::Thinking { .. } | Self::ToolArgumentDelta { .. } | Self::Changed { .. }
        )
    }
}

/// An event as it is stored and sent to the window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Envelope {
    pub seq: i64,
    pub run_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    pub at: i64,
    #[serde(flatten)]
    pub event: RunEvent,
}
