//! Scheduling core (pure Rust, no ROS). See issue #1.
//!
//! The scheduler is a sans-IO state machine: feed it [`Event`]s with the
//! current time (`now_ms`) and it returns the [`Action`]s to perform. It never
//! reads a clock, spawns threads or touches data messages (D44); it only
//! commands steps and records their states.
//!
//! - [`Pipeline`]: static description — steps, their predecessors, and which
//!   step produces each named output.
//! - [`Scheduler`]: every request in flight and how far each one has got.

mod pipeline;
mod scheduler;
mod types;

pub use pipeline::{Pipeline, PipelineError};
pub use scheduler::Scheduler;
pub use types::{Action, Event, LogRecord, Mode, Outcome, RunRequest, StepState, StepStatus};
