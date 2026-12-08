//! Pure-Rust glue used by the ROS node of `pipeline_scheduler` (issue #1).
//! Depends on the contract and the core, never on ROS (D9).
//!
//! - [`PipelinePlan`]: config.toml + module.toml -> core `Pipeline`.
//! - [`check_startup`] / [`build_scheduler`]: startup check over every config.
//! - [`module_dirs`] / [`collect_modules`]: finding module.toml over configs.
//! - [`RequestPipelines`]: request id -> pipeline name, for the action log.
//! - [`LogLine`]: one JSON Lines action-log record (D44).
//! - [`step_command`], [`run_response`], [`step_status`]: contents of the
//!   messages the node sends, as neutral structs (no ROS types).

mod action_log;
mod messages;
mod modules;
mod plan;
mod requests;
mod startup;

pub use action_log::{LogLine, Stamp};
pub use messages::{
    mode_code, run_response, state_code, state_from_code, step_command, step_status, InvalidStateCode,
    RunResponseMsg, StepCommandMsg, StepStatusMsg, MODE_ONCE,
};
pub use modules::{collect_modules, module_dirs};
pub use plan::{PipelinePlan, StepPlan};
pub use requests::RequestPipelines;
pub use startup::{build_scheduler, check_startup, PipelinePort, StartupError, StartupReport, StartupWarning};
