//! Runs and tasks, and the only ways they may change state.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

macro_rules! states {
    ($(#[$meta:meta])* $name:ident { $($(#[$note:meta])* $variant:ident = $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum $name { $($(#[$note])* #[serde(rename = $text)] $variant),+ }
        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant),+];
            pub fn as_str(self) -> &'static str { match self { $(Self::$variant => $text),+ } }
        }
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str(self.as_str()) }
        }
        impl FromStr for $name {
            type Err = String;
            fn from_str(s: &str) -> Result<Self, String> {
                match s { $($text => Ok(Self::$variant),)+ _ => Err(format!("unknown {}: {s}", stringify!($name))) }
            }
        }
    };
}

states!(TaskStatus {
    Created = "CREATED",
    Planned = "PLANNED",
    Queued = "QUEUED",
    Running = "RUNNING",
    WaitingForTool = "WAITING_FOR_TOOL",
    WaitingForApproval = "WAITING_FOR_APPROVAL",
    WaitingForQuota = "WAITING_FOR_QUOTA",
    Validating = "VALIDATING",
    Blocked = "BLOCKED",
    Completed = "COMPLETED",
    PartiallyCompleted = "PARTIALLY_COMPLETED",
    Failed = "FAILED",
    Cancelled = "CANCELLED",
});

impl TaskStatus {
    pub fn is_final(self) -> bool {
        matches!(self, Self::Completed | Self::PartiallyCompleted | Self::Failed | Self::Cancelled)
    }
    pub fn is_active(self) -> bool {
        matches!(
            self,
            Self::Running | Self::WaitingForTool | Self::WaitingForApproval | Self::WaitingForQuota | Self::Validating
        )
    }
    pub fn may_become(self, next: Self) -> bool {
        use TaskStatus::*;
        if self == next {
            return false;
        }
        match self {
            // A failed or half-finished task can be tried again; nothing else leaves a final state.
            Failed | PartiallyCompleted | Cancelled => next == Queued,
            Completed => false,
            Created => matches!(next, Planned | Queued | Cancelled | Failed),
            Planned => matches!(next, Queued | Blocked | Cancelled | Failed),
            Blocked => matches!(next, Queued | Cancelled | Failed),
            Queued => matches!(next, Running | Blocked | WaitingForQuota | Cancelled | Failed),
            // Back to the queue is what happens after a crash.
            Running => {
                matches!(next, Queued | WaitingForTool | WaitingForApproval | WaitingForQuota | Validating)
                    || next.is_final()
            }
            WaitingForTool | WaitingForApproval | WaitingForQuota => {
                matches!(
                    next,
                    Queued | Running | WaitingForApproval | WaitingForTool | Cancelled | Failed | PartiallyCompleted
                )
            }
            Validating => matches!(next, Queued | Running) || next.is_final(),
        }
    }
}

states!(RunStatus {
    Created = "CREATED",
    Planning = "PLANNING",
    Running = "RUNNING",
    Paused = "PAUSED",
    WaitingForApproval = "WAITING_FOR_APPROVAL",
    WaitingForQuota = "WAITING_FOR_QUOTA",
    /// The user takes the question to a website and brings the answer back.
    WaitingForAnswer = "WAITING_FOR_ANSWER",
    /// The app closed while it was working. It can go on from the last saved step.
    Interrupted = "INTERRUPTED",
    Completed = "COMPLETED",
    PartiallyCompleted = "PARTIALLY_COMPLETED",
    Failed = "FAILED",
    Cancelled = "CANCELLED",
});

impl RunStatus {
    pub fn is_final(self) -> bool {
        matches!(self, Self::Completed | Self::PartiallyCompleted | Self::Failed | Self::Cancelled)
    }
    pub fn may_become(self, next: Self) -> bool {
        if self == next {
            return false;
        }
        // What has ended only starts again when somebody asks for it.
        if self.is_final() { self.can_resume() && next == Self::Running } else { next != Self::Created }
    }
    /// Something is being done, or will be as soon as a question is answered.
    pub fn is_active(self) -> bool {
        matches!(self, Self::Created | Self::Planning | Self::Running | Self::WaitingForApproval)
    }
    pub fn can_resume(self) -> bool {
        matches!(
            self,
            Self::Paused
                | Self::Interrupted
                | Self::Failed
                | Self::PartiallyCompleted
                | Self::WaitingForQuota
                | Self::WaitingForAnswer
        )
    }
}

states!(
    /// A picture, a video or a sound that is to be made. What has ended stays as it is: the same once more is a new one.
    MediaStatus {
    Waiting = "WAITING",
    Working = "WORKING",
    Done = "DONE",
    Failed = "FAILED",
    Stopped = "STOPPED",
    }
);

impl MediaStatus {
    pub fn is_final(self) -> bool {
        !matches!(self, Self::Waiting | Self::Working)
    }
    pub fn may_become(self, next: Self) -> bool {
        match self {
            Self::Waiting => !matches!(next, Self::Waiting | Self::Done),
            Self::Working => next.is_final(),
            _ => false,
        }
    }
}

states!(
    /// A text for a website that waits for its answer. Once that is settled, it stays so.
    ErrandStatus {
    Open = "OPEN",
    Answered = "ANSWERED",
    Cancelled = "CANCELLED",
    Expired = "EXPIRED",
    }
);

impl ErrandStatus {
    pub fn may_become(self, next: Self) -> bool {
        self == Self::Open && next != Self::Open
    }
}

states!(
    /// An answer that another program can pick up later or go on from. Once it has ended, it never changes.
    AnswerStatus {
    InProgress = "IN_PROGRESS",
    Completed = "COMPLETED",
    /// A limit cut it off.
    Incomplete = "INCOMPLETE",
    Failed = "FAILED",
    Cancelled = "CANCELLED",
    }
);

impl AnswerStatus {
    pub fn may_become(self, next: Self) -> bool {
        self == Self::InProgress && next != Self::InProgress
    }
    /// A conversation can go on from here.
    pub fn has_words(self) -> bool {
        matches!(self, Self::Completed | Self::Incomplete)
    }
}

states!(
    /// Every operation a tool performs is written down before it starts, so a crash cannot make it run twice.
    ExecutionStatus {
    Requested = "REQUESTED",
    ApprovalPending = "APPROVAL_PENDING",
    Approved = "APPROVED",
    Running = "RUNNING",
    Succeeded = "SUCCEEDED",
    Failed = "FAILED",
    Denied = "DENIED",
    Cancelled = "CANCELLED",
    OutcomeUnknown = "OUTCOME_UNKNOWN",
    }
);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    Instant,
    #[default]
    Smart,
    Coding,
    DeepWork,
    Consensus,
}

impl Mode {
    pub const ALL: &'static [Mode] = &[Self::Instant, Self::Smart, Self::Coding, Self::DeepWork, Self::Consensus];
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Instant => "instant",
            Self::Smart => "smart",
            Self::Coding => "coding",
            Self::DeepWork => "deep-work",
            Self::Consensus => "consensus",
        }
    }
}

impl FromStr for Mode {
    type Err = String;
    fn from_str(text: &str) -> Result<Self, String> {
        Self::ALL.iter().copied().find(|m| m.as_str() == text).ok_or_else(|| format!("unknown mode \"{text}\""))
    }
}

/// What a request is about. The router picks models by this.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskKind {
    #[default]
    Chat,
    Coding,
    Reasoning,
    Extraction,
    Vision,
    Writing,
    Review,
    ToolAgent,
    Orchestration,
}

impl TaskKind {
    pub const ALL: &'static [TaskKind] = &[
        Self::Chat,
        Self::Coding,
        Self::Reasoning,
        Self::Extraction,
        Self::Vision,
        Self::Writing,
        Self::Review,
        Self::ToolAgent,
        Self::Orchestration,
    ];
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Coding => "coding",
            Self::Reasoning => "reasoning",
            Self::Extraction => "extraction",
            Self::Vision => "vision",
            Self::Writing => "writing",
            Self::Review => "review",
            Self::ToolAgent => "tool_agent",
            Self::Orchestration => "orchestration",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Complexity {
    Low,
    #[default]
    Medium,
    High,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finished_task_stays_finished() {
        for next in TaskStatus::ALL {
            assert!(!TaskStatus::Completed.may_become(*next), "{next}");
        }
        assert!(TaskStatus::Failed.may_become(TaskStatus::Queued));
        assert!(!TaskStatus::Failed.may_become(TaskStatus::Running), "a retry goes through the queue");
        assert!(!TaskStatus::Created.may_become(TaskStatus::Completed));
    }

    #[test]
    fn every_unfinished_task_can_be_cancelled() {
        for status in TaskStatus::ALL.iter().filter(|s| !s.is_final()) {
            assert!(status.may_become(TaskStatus::Cancelled), "{status}");
        }
    }

    #[test]
    fn a_crash_puts_active_work_back_in_the_queue() {
        for status in TaskStatus::ALL.iter().filter(|s| s.is_active()) {
            assert!(status.may_become(TaskStatus::Queued), "{status}");
        }
    }

    #[test]
    fn a_finished_run_only_starts_again() {
        use RunStatus::*;
        assert!(Failed.may_become(Running) && !Failed.may_become(Completed));
        assert!(!Completed.may_become(Running) && !Cancelled.may_become(Running));
        assert!(Paused.may_become(Running) && Running.may_become(Interrupted));
        assert!(Created.is_active() && !Paused.is_active() && !Completed.is_active());
        assert!(!WaitingForAnswer.is_active() && WaitingForAnswer.can_resume(), "the app itself has nothing to do");
    }

    #[test]
    fn a_text_for_a_website_is_settled_once() {
        for (now, next) in ErrandStatus::ALL.iter().flat_map(|a| ErrandStatus::ALL.iter().map(move |b| (*a, *b))) {
            let may = now == ErrandStatus::Open && next != ErrandStatus::Open;
            assert_eq!(now.may_become(next), may, "{now} to {next}");
        }
    }

    #[test]
    fn an_answer_for_a_program_ends_once() {
        for (now, next) in AnswerStatus::ALL.iter().flat_map(|a| AnswerStatus::ALL.iter().map(move |b| (*a, *b))) {
            let may = now == AnswerStatus::InProgress && next != AnswerStatus::InProgress;
            assert_eq!(now.may_become(next), may, "{now} to {next}");
        }
        assert!(AnswerStatus::Incomplete.has_words() && !AnswerStatus::Failed.has_words());
    }

    #[test]
    fn states_read_back_from_their_text() {
        for s in TaskStatus::ALL {
            assert_eq!(s.as_str().parse::<TaskStatus>().unwrap(), *s);
        }
        assert!("DONE".parse::<RunStatus>().is_err());
        assert_eq!("deep-work".parse::<Mode>().unwrap(), Mode::DeepWork);
    }
}
