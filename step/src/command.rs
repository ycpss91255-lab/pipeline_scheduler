//! `StepCommand` handling (doc/contract.md 1.2). A node keeps only the
//! commands for its own step (`scheduler.step`). The dispatcher keeps one
//! run per request and returns the `StepStatus`es to publish, so the ROS
//! layer does no bookkeeping of its own:
//! - ONCE: STARTED now; DONE (with or without detail) / FAILED / TIMEOUT when the node finishes it
//!   ([`Dispatcher::finish`]). Several ONCE requests run side by side.
//! - CONTINUOUS: STARTED under the starting request_id (G6). A new
//!   CONTINUOUS ends the old run with DONE and restarts under the new id;
//!   STOP reports DONE for it; ONCE meanwhile fails.
//! - mode 0 / unknown for this step: FAILED `invalid mode <n>`.
//! - STOP while idle or while only ONCE runs: ignored.

use std::time::Duration;

use crate::status::{Status, StepRun};

/// FAILED detail of a ONCE still waiting for its inputs when CONTINUOUS
/// arrives (the ROS layer cancels the wait, then finishes it with this).
pub const SWITCHED_TO_CONTINUOUS: &str = "step switched to continuous";

/// Run mode of a `StepCommand`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Once,
    Continuous,
    Stop,
}

impl Mode {
    /// The mode of `StepCommand.mode`; `None` for 0 (unset) or an unknown code.
    pub fn from_msg(code: u8) -> Option<Self> {
        match code {
            1 => Some(Mode::Once),
            2 => Some(Mode::Continuous),
            3 => Some(Mode::Stop),
            _ => None,
        }
    }
}

/// One received `StepCommand`, ROS-free (`params` as key/value pairs).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub request_id: String,
    pub step: String,
    pub mode: u8,
    pub params: Vec<(String, String)>,
    /// Time this step may take (min of the step timeout and the request's
    /// remaining time); a ONCE waits for its inputs at most this long.
    pub timeout_ms: u32,
}

/// What the node has to do for a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Not for this node (other step), or nothing to do.
    Ignore,
    /// A command for this step that cannot be carried out; the reason
    /// (already reported as FAILED).
    Invalid(String),
    /// Run the step once for `request_id`, then [`Dispatcher::finish`] it.
    RunOnce {
        request_id: String,
        params: Vec<(String, String)>,
    },
    /// Keep running; every iteration belongs to `request_id` (G6).
    StartContinuous {
        request_id: String,
        params: Vec<(String, String)>,
    },
    /// Stop continuous running.
    Stop,
}

/// How the node finished a ONCE request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// DONE with a detail (e.g. the items skipped); empty is the same as `Done`.
    DoneWith(String),
    Failed(String),
    Timeout(String),
}

/// The result of one command: what to do, and the statuses to publish (in order).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handled {
    pub action: Action,
    pub statuses: Vec<Status>,
}

/// Command filter and run bookkeeping of one step.
#[derive(Debug, Clone)]
pub struct Dispatcher {
    step: String,
    once: Vec<StepRun>,
    continuous: Option<StepRun>,
}

impl Dispatcher {
    /// Dispatcher for step `step` (the value of `scheduler.step`).
    pub fn new(step: &str) -> Self {
        Self {
            step: step.to_string(),
            once: Vec::new(),
            continuous: None,
        }
    }

    /// Handle one command received at `now`.
    pub fn on_command(&mut self, cmd: Command, now: Duration) -> Handled {
        if cmd.step != self.step {
            return handled(Action::Ignore, vec![]);
        }
        let Some(mode) = Mode::from_msg(cmd.mode) else {
            return self.reject(&cmd.request_id, format!("invalid mode {}", cmd.mode), now);
        };
        match mode {
            Mode::Once if self.continuous.is_some() => {
                self.reject(&cmd.request_id, "step is running continuously".into(), now)
            }
            Mode::Once => {
                let (run, started) = StepRun::start(&cmd.request_id, &self.step, now);
                self.once.push(run);
                let action = Action::RunOnce {
                    request_id: cmd.request_id,
                    params: cmd.params,
                };
                handled(action, vec![started])
            }
            Mode::Continuous => {
                let mut statuses: Vec<Status> =
                    self.continuous.take().map(|old| old.done(now)).into_iter().collect();
                let (run, started) = StepRun::start(&cmd.request_id, &self.step, now);
                self.continuous = Some(run);
                statuses.push(started);
                let action = Action::StartContinuous {
                    request_id: cmd.request_id,
                    params: cmd.params,
                };
                handled(action, statuses)
            }
            Mode::Stop => match self.continuous.take() {
                Some(run) => handled(Action::Stop, vec![run.done(now)]),
                None => handled(Action::Ignore, vec![]),
            },
        }
    }

    /// The node finished ONCE request `request_id` at `now`: its status, or
    /// `None` if that request is not running (unknown or already finished).
    pub fn finish(&mut self, request_id: &str, outcome: Outcome, now: Duration) -> Option<Status> {
        let i = self.once.iter().position(|r| r.request_id() == request_id)?;
        let run = self.once.remove(i);
        Some(match outcome {
            Outcome::Done => run.done(now),
            Outcome::DoneWith(detail) => run.done_with(now, &detail),
            Outcome::Failed(reason) => run.failed(now, &reason),
            Outcome::Timeout(reason) => run.timeout(now, &reason),
        })
    }

    /// Running ONCE requests, in arrival order.
    pub fn once_requests(&self) -> Vec<&str> {
        self.once.iter().map(StepRun::request_id).collect()
    }

    /// The request the CONTINUOUS run belongs to, if any.
    pub fn continuous_request(&self) -> Option<&str> {
        self.continuous.as_ref().map(StepRun::request_id)
    }

    /// Whether the step is in CONTINUOUS mode.
    pub fn is_continuous(&self) -> bool {
        self.continuous.is_some()
    }

    /// A command that cannot run: FAILED at once with `reason`.
    fn reject(&self, request_id: &str, reason: String, now: Duration) -> Handled {
        let (run, _) = StepRun::start(request_id, &self.step, now);
        let failed = run.failed(now, &reason);
        handled(Action::Invalid(reason), vec![failed])
    }
}

fn handled(action: Action, statuses: Vec<Status>) -> Handled {
    Handled { action, statuses }
}
