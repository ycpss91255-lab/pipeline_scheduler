//! Parameter names (values come from the parameter file; no defaults in
//! code, D50) and the scheduler's endpoint names (doc/contract.md 1.5).

use std::fmt;

/// The node's step name (`[[step]].name`).
pub const PARAM_STEP: &str = "scheduler.step";
/// Whether wiring layer 4 is applied (bool).
pub const PARAM_WIRING_ENABLED: &str = "scheduler.wiring.enabled";
/// Full name of the scheduler node, e.g. `/vision/pipeline_scheduler`.
pub const PARAM_SCHEDULER_NODE: &str = "scheduler.node";
/// How many request_ids each paired input port keeps (integer, > 0).
pub const PARAM_INPUT_BUFFER: &str = "scheduler.input_buffer";

/// Absolute topic names of the scheduler's endpoints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchedulerTopics {
    pub step_command: String,
    pub step_status: String,
    pub wiring: String,
}

/// `scheduler.node` is not an absolute node name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchedulerNodeError(pub String);

impl fmt::Display for SchedulerNodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "parameter '{PARAM_SCHEDULER_NODE}': {:?} is not an absolute node name (e.g. /vision/pipeline_scheduler)",
            self.0
        )
    }
}

impl std::error::Error for SchedulerNodeError {}

/// The scheduler's private endpoints `<node>/{step_command,step_status,wiring}`.
pub fn scheduler_topics(node: &str) -> Result<SchedulerTopics, SchedulerNodeError> {
    let valid = node
        .strip_prefix('/')
        .is_some_and(|rest| !rest.is_empty() && rest.split('/').all(|s| !s.is_empty()));
    if !valid {
        return Err(SchedulerNodeError(node.to_string()));
    }
    Ok(SchedulerTopics {
        step_command: format!("{node}/step_command"),
        step_status: format!("{node}/step_status"),
        wiring: format!("{node}/wiring"),
    })
}
