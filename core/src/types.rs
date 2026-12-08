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
    /// A module reported FAILED or TIMEOUT for a step; steps not yet
    /// commanded are logged SKIPPED and never commanded (decision (a)).
    Failed,
}

/// One action-log entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogRecord {
    pub request_id: String,
    pub step: String,
    pub state: StepState,
    pub duration_ms: u64,
    /// The module's reason for a module-reported FAILED / TIMEOUT, the items
    /// a module skipped in a DONE (if any), or why the scheduler skipped a
    /// step after a failure or timeout; otherwise empty.
    pub detail: String,
}

/// A request to run one pipeline once. Its id is created by the scheduler
/// and returned in [`Action::Accepted`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRequest {
    /// Name of the pipeline to run (d).
    pub pipeline: String,
    /// Requested outputs; empty = run every step (D29).
    pub outputs: Vec<String>,
    /// Total deadline counted from request arrival (D30); 0 = the pipeline's `timeout_ms` (G5).
    pub deadline_ms: u64,
    /// Request params (key, value), forwarded unchanged in every [`Action::Command`].
    pub params: Vec<(String, String)>,
}

/// A module reporting the state of one step of one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepStatus {
    pub request_id: String,
    pub step: String,
    pub state: StepState,
    /// Why the step failed / timed out, or the items skipped in a DONE
    /// (read for DONE, FAILED and TIMEOUT only).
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
    /// The request was refused; it never got an id.
    Rejected { reason: String },
    /// Run `step` for the request. `timeout_ms` = how long the step may
    /// take: min(the step's own `timeout_ms` if set, the request's time left
    /// when commanded); always > 0 (at the deadline the request times out
    /// instead). A module waits for its paired inputs at most this long.
    Command { request_id: String, step: String, mode: Mode, params: Vec<(String, String)>, timeout_ms: u64 },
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
