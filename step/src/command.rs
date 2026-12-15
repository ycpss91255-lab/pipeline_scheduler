use std::time::Duration;

use crate::status::{Status, StepRun};

pub const SWITCHED_TO_CONTINUOUS: &str = "step switched to continuous";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Once,
    Continuous,
    Stop,
}

impl Mode {
    pub fn from_msg(code: u8) -> Option<Self> {
        match code {
            1 => Some(Mode::Once),
            2 => Some(Mode::Continuous),
            3 => Some(Mode::Stop),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub request_id: String,
    pub step: String,
    pub mode: u8,
    pub params: Vec<(String, String)>,
    pub timeout_ms: u32,
    pub skipped_inputs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Ignore,
    Invalid(String),
    RunOnce {
        request_id: String,
        params: Vec<(String, String)>,
    },
    StartContinuous {
        request_id: String,
        params: Vec<(String, String)>,
    },
    Stop,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Done,
    DoneWith(String),
    Failed(String),
    Timeout(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handled {
    pub action: Action,
    pub statuses: Vec<Status>,
}

#[derive(Debug, Clone)]
pub struct Dispatcher {
    step: String,
    once: Vec<StepRun>,
    continuous: Option<StepRun>,
}

impl Dispatcher {
    pub fn new(step: &str) -> Self {
        Self {
            step: step.to_string(),
            once: Vec::new(),
            continuous: None,
        }
    }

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
            Mode::Continuous if self.continuous_request() == Some(cmd.request_id.as_str()) => {
                handled(Action::Ignore, vec![])
            }
            Mode::Continuous => {
                let mut statuses: Vec<Status> = self
                    .continuous
                    .take()
                    .map(|old| old.done(now))
                    .into_iter()
                    .collect();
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

    pub fn finish(&mut self, request_id: &str, outcome: Outcome, now: Duration) -> Option<Status> {
        let i = self
            .once
            .iter()
            .position(|r| r.request_id() == request_id)?;
        let run = self.once.remove(i);
        Some(match outcome {
            Outcome::Done => run.done(now),
            Outcome::DoneWith(detail) => run.done_with(now, &detail),
            Outcome::Failed(reason) => run.failed(now, &reason),
            Outcome::Timeout(reason) => run.timeout(now, &reason),
        })
    }

    pub fn once_requests(&self) -> Vec<&str> {
        self.once.iter().map(StepRun::request_id).collect()
    }

    pub fn continuous_request(&self) -> Option<&str> {
        self.continuous.as_ref().map(StepRun::request_id)
    }

    pub fn is_continuous(&self) -> bool {
        self.continuous.is_some()
    }

    fn reject(&self, request_id: &str, reason: String, now: Duration) -> Handled {
        let (run, _) = StepRun::start(request_id, &self.step, now);
        let failed = run.failed(now, &reason);
        handled(Action::Invalid(reason), vec![failed])
    }
}

fn handled(action: Action, statuses: Vec<Status>) -> Handled {
    Handled { action, statuses }
}
