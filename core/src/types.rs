#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Once,
    Continuous,
    Stop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepState {
    Started,
    Done,
    Failed,
    Skipped,
    Timeout,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Completed,
    TimedOut,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogRecord {
    pub request_id: String,
    pub step: String,
    pub state: StepState,
    pub duration_ms: u64,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRequest {
    pub pipeline: String,
    pub outputs: Vec<String>,
    pub deadline_ms: u64,
    pub params: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepStatus {
    pub request_id: String,
    pub step: String,
    pub state: StepState,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Run(RunRequest),
    Status(StepStatus),
    Tick,
    Startup,
    Shutdown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Accepted {
        request_id: String,
    },
    Rejected {
        reason: String,
    },
    Command {
        request_id: String,
        step: String,
        mode: Mode,
        params: Vec<(String, String)>,
        timeout_ms: u64,
        skipped_inputs: Vec<String>,
    },
    WarnContinuousRetry {
        step: String,
        resends: u64,
    },
    Log(LogRecord),
    Finished {
        request_id: String,
        outcome: Outcome,
    },
}

impl Action {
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
