//! `StepCommand` handling (doc/contract.md 1.2): a node keeps only the
//! commands for its own step (`scheduler.step`) and tracks its run mode.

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
}

/// What the node has to do for a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Not for this node (other step), or nothing to do.
    Ignore,
    /// A command for this step that cannot be carried out; the reason.
    Invalid(String),
    /// Run the step once for `request_id`.
    RunOnce {
        request_id: String,
        params: Vec<(String, String)>,
    },
    /// Keep running; every iteration reports under `request_id` (G6).
    StartContinuous {
        request_id: String,
        params: Vec<(String, String)>,
    },
    /// Stop continuous running.
    Stop,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum State {
    Idle,
    Once(String),
    Continuous(String),
}

/// Command filter and mode state machine of one step.
#[derive(Debug, Clone)]
pub struct Dispatcher {
    step: String,
    state: State,
}

impl Dispatcher {
    /// Dispatcher for step `step` (the value of `scheduler.step`).
    pub fn new(step: &str) -> Self {
        Self {
            step: step.to_string(),
            state: State::Idle,
        }
    }

    /// Handle one command and say what to do.
    pub fn on_command(&mut self, cmd: Command) -> Action {
        if cmd.step != self.step {
            return Action::Ignore;
        }
        let Some(mode) = Mode::from_msg(cmd.mode) else {
            return Action::Invalid(format!("invalid mode {}", cmd.mode));
        };
        match (mode, &self.state) {
            (Mode::Once, State::Continuous(id)) => Action::Invalid(format!(
                "mode ONCE while running CONTINUOUS for request {id}"
            )),
            (Mode::Once, _) => {
                self.state = State::Once(cmd.request_id.clone());
                Action::RunOnce {
                    request_id: cmd.request_id,
                    params: cmd.params,
                }
            }
            (Mode::Continuous, _) => {
                self.state = State::Continuous(cmd.request_id.clone());
                Action::StartContinuous {
                    request_id: cmd.request_id,
                    params: cmd.params,
                }
            }
            (Mode::Stop, State::Continuous(_)) => {
                self.state = State::Idle;
                Action::Stop
            }
            (Mode::Stop, _) => Action::Ignore,
        }
    }

    /// The ONCE run has reported DONE / FAILED / TIMEOUT: back to idle.
    pub fn once_finished(&mut self) {
        if matches!(self.state, State::Once(_)) {
            self.state = State::Idle;
        }
    }

    /// The request the step is running for, if any.
    pub fn active_request(&self) -> Option<&str> {
        match &self.state {
            State::Idle => None,
            State::Once(id) | State::Continuous(id) => Some(id),
        }
    }

    /// Whether the step is in CONTINUOUS mode.
    pub fn is_continuous(&self) -> bool {
        matches!(self.state, State::Continuous(_))
    }
}
