use std::fmt;

use pipeline_scheduler_core::{Action, LogRecord, Mode, StepState};

use crate::Stamp;

pub const MODE_ONCE: u8 = 1;
pub const MODE_CONTINUOUS: u8 = 2;
pub const MODE_STOP: u8 = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepCommandMsg {
    pub request_id: String,
    pub step: String,
    pub mode: u8,
    pub params: Vec<(String, String)>,
    pub timeout_ms: u32,
    pub skipped_inputs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunResponseMsg {
    pub request_id: String,
    pub accepted: bool,
    pub reason: String,
}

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
        Mode::Continuous => MODE_CONTINUOUS,
        Mode::Stop => MODE_STOP,
    }
}

pub fn step_command(action: &Action) -> Option<StepCommandMsg> {
    match action {
        Action::Command {
            request_id,
            step,
            mode,
            params,
            timeout_ms,
            skipped_inputs,
        } => Some(StepCommandMsg {
            request_id: request_id.clone(),
            step: step.clone(),
            mode: mode_code(*mode),
            params: params.clone(),
            timeout_ms: u32::try_from(*timeout_ms).unwrap_or(u32::MAX),
            skipped_inputs: skipped_inputs.clone(),
        }),
        _ => None,
    }
}

pub fn run_response(action: &Action) -> Option<RunResponseMsg> {
    match action {
        Action::Accepted { request_id } => Some(RunResponseMsg {
            request_id: request_id.clone(),
            accepted: true,
            reason: String::new(),
        }),
        Action::Rejected { reason } => Some(RunResponseMsg {
            request_id: String::new(),
            accepted: false,
            reason: reason.clone(),
        }),
        _ => None,
    }
}

pub fn state_code(state: StepState) -> u8 {
    match state {
        StepState::Started => 1,
        StepState::Done => 2,
        StepState::Failed => 3,
        StepState::Timeout => 4,
        StepState::Skipped => 5,
    }
}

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
