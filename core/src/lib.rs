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
//! - [`Pipeline`]: builder for one named pipeline with its default request
//!   timeout (`Pipeline::new(name, timeout_ms)`, `[pipeline] timeout_ms`),
//!   made of steps with their predecessors (`step(name, deps)`, or
//!   `step_with(name, deps, StepOpts)` for a per-step `timeout_ms` and the
//!   request param keys the step accepts) and named outputs mapped to the
//!   step producing them (`output(name, step)`). Declaration order does not
//!   matter.
//! - [`Scheduler::new`] takes every pipeline (d) and refuses invalid ones with
//!   *every* [`PipelineError`] found: duplicate pipeline, step name used by
//!   several pipelines (a command carries no pipeline name), zero timeout,
//!   duplicate step, dependency on an unknown step, output from an unknown
//!   step, dependency cycle.
//! - [`Scheduler::handle`]`(event, now_ms) -> Vec<Action>`: the only way state
//!   changes. Actions are returned in the order they must be carried out.
//! - [`Scheduler::next_deadline`]: when the next [`Event::Tick`] is due.
//!
//! Events in: [`Event::Run`] (a request), [`Event::Status`] (a module reports
//! a step), [`Event::Tick`] (time passed). Actions out:
//! [`Action::Accepted`] (with the request id the scheduler created) /
//! [`Action::Rejected`], [`Action::Command`] (run a step for a request,
//! [`Mode::Once`], with the request params), [`Action::Log`] (one action-log
//! record, D44), and [`Action::Finished`] with an [`Outcome`].
//!
//! # Time
//!
//! - `now_ms` is supplied by the caller on every `handle`: any monotonic
//!   millisecond clock (a fake clock in tests). If it goes backwards, nothing
//!   panics and the affected durations count as 0.
//! - A request's deadline is `arrival now_ms + deadline_ms` (D30);
//!   `deadline_ms = 0` uses the pipeline's `timeout_ms` (G5), so every request
//!   has a deadline. A step with its own `timeout_ms` must also be DONE within
//!   that time from its command. A deadline has passed once `now_ms >= deadline`.
//! - **Deadlines are checked before the event is applied.** A status
//!   arriving exactly at or after a deadline is ignored, and the request times
//!   out instead.
//! - Deadlines fire only inside `handle`. After each call, the outer layer
//!   should arm a one-shot timer for [`Scheduler::next_deadline`] (if `Some`)
//!   and send a `Tick` when it fires. Periodic ticks also work.
//!
//! # Rules
//!
//! **Run.** A request is rejected (with a reason, and nothing else) if it
//! names an unknown pipeline, an unknown output of that pipeline, or a param
//! key that no step of the pipeline accepts. Otherwise it gets the next id
//! (`r1`, `r2`, ... never reused within one scheduler) and the order of
//! actions is: `Accepted`, then a SKIPPED log for every step the requested
//! outputs do not need (D29; empty `outputs` means all steps), then a
//! `Command` for every needed step with no pending predecessors. Params go
//! unchanged into every `Command`.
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
//! | STARTED    | first one: log STARTED (0 ms), and the step's duration restarts |
//! | DONE       | log DONE (with its `detail`), command newly ready steps; `Completed` once every step is DONE/SKIPPED |
//! | FAILED     | log FAILED with `detail`, skip the rest (below), finish `Failed` |
//! | TIMEOUT    | module-side timeout (D30): same as FAILED, logged as TIMEOUT |
//! | SKIPPED    | ignored: skipping is the scheduler's decision |
//!
//! **Failure (a).** Every step not yet commanded is logged SKIPPED, in
//! declaration order: with detail `upstream <step> failed` (or `timed out`)
//! if it depends on the failed step, else `request failed`. Steps still
//! running in other branches get no record and are not told to stop; their
//! later reports are ignored.
//!
//! **Timeout (b).** When the request deadline or a step's own deadline
//! passes, every running step is logged TIMEOUT and every step never
//! commanded is logged SKIPPED (`request timed out`), in declaration order,
//! then the request finishes `TimedOut`. Requests time out in acceptance order.
//!
//! **Durations** (`duration_ms`) are measured from the first STARTED, or
//! from the command if no STARTED came; a step past its own `timeout_ms`
//! counts from its command. STARTED and SKIPPED are 0.
//!
//! **Finished** requests are forgotten, so a later status for them is ignored.
//!
//! # Example
//!
//! ```
//! use pipeline_scheduler_core::*;
//!
//! let pipeline = Pipeline::new("vis", 1000)
//!     .step_with("a", &[], StepOpts::new().accepts(&["level"]))
//!     .step("b", &["a"])
//!     .output("out", "b");
//! let mut s = Scheduler::new(vec![pipeline]).expect("valid pipeline");
//!
//! let params = vec![("level".to_string(), "3".to_string())];
//! let run = RunRequest { pipeline: "vis".into(), outputs: vec![], deadline_ms: 0, params: params.clone() };
//! let out = s.handle(Event::Run(run), 0);
//! assert_eq!(out[0], Action::Accepted { request_id: "r1".into() });
//! assert!(out.contains(&Action::Command {
//!     request_id: "r1".into(), step: "a".into(), mode: Mode::Once, params, timeout_ms: 1000,
//! }));
//! assert_eq!(s.next_deadline(), Some(1000)); // deadline_ms = 0: the pipeline's timeout_ms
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

pub use pipeline::{Pipeline, PipelineError, StepOpts};
pub use scheduler::Scheduler;
pub use types::{Action, Event, LogRecord, Mode, Outcome, RunRequest, StepState, StepStatus};
