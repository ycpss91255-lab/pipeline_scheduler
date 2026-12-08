//! Public vocabulary: events in, actions out.

/// How a step is commanded. Only one-shot execution exists for now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Once,
}

/// State of one step of one request, as reported by modules or set by the scheduler.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepState {
    Started,
    Done,
    Failed,
    Skipped,
    Timeout,
}

/// How a request ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Completed,
    TimedOut,
    /// A module reported FAILED or TIMEOUT for a step; downstream steps are
    /// not commanded (interim rule).
    Failed,
}

/// One action-log entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogRecord {
    pub request_id: String,
    pub step: String,
    pub state: StepState,
    pub duration_ms: u64,
    /// The module's reason, for module-reported FAILED / TIMEOUT; otherwise empty.
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRequest {
    pub request_id: String,
    /// Requested outputs; empty = run every step (D29).
    pub outputs: Vec<String>,
    /// Total deadline counted from request arrival; None = no deadline (D30).
    pub deadline_ms: Option<u64>,
}

/// A module reporting the state of one step of one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepStatus {
    pub request_id: String,
    pub step: String,
    pub state: StepState,
    /// Why the step failed / timed out (read for FAILED and TIMEOUT only).
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Run(RunRequest),
    Status(StepStatus),
    /// Time passed; lets deadlines fire when nothing else happens.
    Tick,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Accepted { request_id: String },
    Rejected { request_id: String, reason: String },
    Command { request_id: String, step: String, mode: Mode },
    Log(LogRecord),
    Finished { request_id: String, outcome: Outcome },
}

impl Action {
    /// A log record without detail.
    pub(crate) fn log(request_id: &str, step: &str, state: StepState, duration_ms: u64) -> Self {
        Self::log_detail(request_id, step, state, duration_ms, String::new())
    }

    pub(crate) fn log_detail(
        request_id: &str,
        step: &str,
        state: StepState,
        duration_ms: u64,
        detail: String,
    ) -> Self {
        Action::Log(LogRecord {
            request_id: request_id.to_string(),
            step: step.to_string(),
            state,
            duration_ms,
            detail,
        })
    }
}
