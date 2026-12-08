//! Scheduling core of `pipeline_scheduler` (issue #1): pure Rust, no ROS (D9).
//!
//! The scheduler is the *conductor* of D44: it tells steps when to run and
//! records what they report. Data flows directly between modules and never
//! passes through here; no type in this crate carries a data message.
//!
//! The core is **sans-IO**: it never reads a clock, spawns a thread or does
//! I/O. The outer layer (the rclrs node) turns ROS traffic into [`Event`]s,
//! calls [`Scheduler::handle`], and carries out the [`Action`]s it returns.
//!
//! # API
//!
//! - [`Pipeline`]: builder for the static definition, made of steps with
//!   their predecessors (`step(name, deps)`) and named outputs mapped to the
//!   step producing them (`output(name, step)`). Declaration order does not
//!   matter.
//! - [`Scheduler::new`] validates the pipeline and refuses an invalid one with
//!   *every* [`PipelineError`] found: duplicate step, dependency on an unknown
//!   step, output from an unknown step, dependency cycle.
//! - [`Scheduler::handle`]`(event, now_ms) -> Vec<Action>`: the only way state
//!   changes. Actions are returned in the order they must be carried out.
//! - [`Scheduler::next_deadline`]: when the next [`Event::Tick`] is due.
//!
//! Events in: [`Event::Run`] (a request), [`Event::Status`] (a module reports
//! a step), [`Event::Tick`] (time passed). Actions out:
//! [`Action::Accepted`] / [`Action::Rejected`], [`Action::Command`] (run a step
//! for a request, [`Mode::Once`]), [`Action::Log`] (one action-log record,
//! D44), and [`Action::Finished`] with an [`Outcome`].
//!
//! # Time
//!
//! - `now_ms` is supplied by the caller on every `handle`: any monotonic
//!   millisecond clock (a fake clock in tests). If it goes backwards, nothing
//!   panics and the affected durations count as 0.
//! - A request's deadline is `arrival now_ms + deadline_ms` (D30). It has
//!   passed once `now_ms >= deadline`.
//! - **Deadlines are checked before the event is applied.** A status
//!   arriving exactly at or after its request's deadline is ignored, and the
//!   request times out instead. A request whose deadline has already passed on
//!   arrival (e.g. `deadline_ms = Some(0)`) is accepted and immediately timed
//!   out within the same `handle`, without any command.
//! - Deadlines fire only inside `handle`. After each call, the outer layer
//!   should arm a one-shot timer for [`Scheduler::next_deadline`] (if `Some`)
//!   and send a `Tick` when it fires. Periodic ticks also work.
//!
//! # Rules
//!
//! **Run.** A request is rejected (with a reason, and nothing else for it)
//! if its `request_id` is already in flight or it names an unknown output.
//! Otherwise the order of actions is: `Accepted`, then a SKIPPED log for every
//! step the requested outputs do not need (D29; empty `outputs` means all
//! steps), then a `Command` for every needed step with no pending
//! predecessors.
//!
//! **Join.** A step is commanded exactly once, when all its predecessors are
//! DONE or SKIPPED (D34, D40).
//!
//! **Statuses** count only for a step that has been commanded and is still
//! running, in a request in flight. Anything else is ignored without an
//! error: unknown request or step, a step not yet commanded, a duplicate
//! STARTED, a status after the request finished.
//!
//! | reported   | effect |
//! |------------|--------|
//! | STARTED    | first one: log STARTED (0 ms), and the step's timer restarts |
//! | DONE       | log DONE, command newly ready steps; `Completed` once every step is DONE/SKIPPED |
//! | FAILED     | log FAILED with `detail`, finish `Failed` *(interim)* |
//! | TIMEOUT    | module-side timeout (D30): same as FAILED, logged as TIMEOUT *(interim)* |
//! | SKIPPED    | ignored: skipping is the scheduler's decision |
//!
//! **Request deadline.** Every step not yet settled is logged TIMEOUT, then
//! the request finishes with `TimedOut`. Requests time out in `request_id`
//! order.
//!
//! **Durations** (`duration_ms`) are measured from the first STARTED, or
//! from the command if no STARTED came. STARTED and SKIPPED are 0. A TIMEOUT
//! for a step that was never commanded is 0.
//!
//! **Finished** requests are forgotten, so a later status for them is
//! ignored and their `request_id` may be reused.
//!
//! # Interim behaviour (spec gaps reported, may change)
//!
//! - FAILED or module TIMEOUT ends the whole request at once (`Outcome::Failed`).
//!   Downstream steps are neither commanded nor logged. Steps still running in
//!   other branches are not told to stop and get no log record.
//! - At the request deadline, a step that was never commanded is logged
//!   TIMEOUT (0 ms) rather than SKIPPED.
//! - A request without a deadline whose module never answers stays in flight
//!   forever. There is no default deadline and no per-step wait limit.
//!
//! # Example
//!
//! ```
//! use pipeline_scheduler_core::*;
//!
//! let pipeline = Pipeline::new().step("a", &[]).step("b", &["a"]).output("out", "b");
//! let mut s = Scheduler::new(pipeline).expect("valid pipeline");
//!
//! let run = RunRequest { request_id: "r1".into(), outputs: vec![], deadline_ms: Some(1000) };
//! let out = s.handle(Event::Run(run), 0);
//! assert!(out.contains(&Action::Command { request_id: "r1".into(), step: "a".into(), mode: Mode::Once }));
//! assert_eq!(s.next_deadline(), Some(1000));
//!
//! let done = |step: &str| Event::Status(StepStatus {
//!     request_id: "r1".into(), step: step.into(), state: StepState::Done, detail: String::new(),
//! });
//! s.handle(done("a"), 10); // commands b
//! let out = s.handle(done("b"), 30);
//! assert!(out.contains(&Action::Finished { request_id: "r1".into(), outcome: Outcome::Completed }));
//! assert_eq!(s.next_deadline(), None);
//! ```

mod pipeline;
mod scheduler;
mod types;

pub use pipeline::{Pipeline, PipelineError};
pub use scheduler::Scheduler;
pub use types::{Action, Event, LogRecord, Mode, Outcome, RunRequest, StepState, StepStatus};
