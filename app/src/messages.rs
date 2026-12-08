//! Contents of the messages the node sends or reads, as neutral structs
//! (no ROS types). Codes follow StepCommand.msg and StepStatus.msg.

use std::fmt;

use pipeline_scheduler_core::{Action, LogRecord, Mode, StepState};

use crate::Stamp;

/// StepCommand.ONCE.
pub const MODE_ONCE: u8 = 1;

/// StepCommand fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepCommandMsg {
    pub request_id: String,
    pub step: String,
    pub mode: u8,
    /// (key, value) pairs of diagnostic_msgs/KeyValue.
    pub params: Vec<(String, String)>,
    /// How long the step may take (ms), saturating at `u32::MAX`.
    pub timeout_ms: u32,
}

/// Run response fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunResponseMsg {
    pub request_id: String,
    pub accepted: bool,
    pub reason: String,
}

/// StepStatus fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepStatusMsg {
    pub request_id: String,
    pub step: String,
    pub state: u8,
    pub detail: String,
    pub duration_ms: u32,
    pub stamp: Stamp,
}

pub fn mode_code(mode: Mode) -> u8 {
    match mode {
        Mode::Once => MODE_ONCE,
    }
}

/// `Some` for `Action::Command` only.
pub fn step_command(action: &Action) -> Option<StepCommandMsg> {
    match action {
        Action::Command { request_id, step, mode, params, timeout_ms } => Some(StepCommandMsg {
            request_id: request_id.clone(),
            step: step.clone(),
            mode: mode_code(*mode),
            params: params.clone(),
            timeout_ms: u32::try_from(*timeout_ms).unwrap_or(u32::MAX),
        }),
        _ => None,
    }
}

/// `Some` for `Action::Accepted` and `Action::Rejected` (empty request_id).
pub fn run_response(action: &Action) -> Option<RunResponseMsg> {
    match action {
        Action::Accepted { request_id } => {
            Some(RunResponseMsg { request_id: request_id.clone(), accepted: true, reason: String::new() })
        }
        Action::Rejected { reason } => {
            Some(RunResponseMsg { request_id: String::new(), accepted: false, reason: reason.clone() })
        }
        _ => None,
    }
}

/// StepStatus state code: STARTED=1, DONE=2, FAILED=3, TIMEOUT=4, SKIPPED=5.
pub fn state_code(state: StepState) -> u8 {
    match state {
        StepState::Started => 1,
        StepState::Done => 2,
        StepState::Failed => 3,
        StepState::Timeout => 4,
        StepState::Skipped => 5,
    }
}

/// A received StepStatus state code that is unset (0) or unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidStateCode(pub u8);

impl fmt::Display for InvalidStateCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid StepStatus state code {}", self.0)
    }
}

impl std::error::Error for InvalidStateCode {}

pub fn state_from_code(code: u8) -> Result<StepState, InvalidStateCode> {
    match code {
        1 => Ok(StepState::Started),
        2 => Ok(StepState::Done),
        3 => Ok(StepState::Failed),
        4 => Ok(StepState::Timeout),
        5 => Ok(StepState::Skipped),
        _ => Err(InvalidStateCode(code)),
    }
}

/// The StepStatus publishing one action-log record; `duration_ms` saturates at `u32::MAX`.
pub fn step_status(record: &LogRecord, stamp: Stamp) -> StepStatusMsg {
    StepStatusMsg {
        request_id: record.request_id.clone(),
        step: record.step.clone(),
        state: state_code(record.state),
        detail: record.detail.clone(),
        duration_ms: u32::try_from(record.duration_ms).unwrap_or(u32::MAX),
        stamp,
    }
}
