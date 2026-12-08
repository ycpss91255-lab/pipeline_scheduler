//! `StepStatus` content (doc/contract.md 1.3). Time is passed in as a
//! `Duration` since the clock's epoch (the ROS clock), so tests use a fake.

use std::time::Duration;

/// `StepStatus.state` values the node reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Started,
    Done,
    Failed,
    Timeout,
}

impl State {
    /// The `StepStatus` constant.
    pub fn code(self) -> u8 {
        match self {
            State::Started => 1,
            State::Done => 2,
            State::Failed => 3,
            State::Timeout => 4,
        }
    }
}

/// One `StepStatus` report, ROS-free.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub request_id: String,
    pub step: String,
    pub state: State,
    pub detail: String,
    pub duration_ms: u32,
    pub stamp: Duration,
}

impl Status {
    /// `stamp` as `builtin_interfaces/Time` (`sec`, `nanosec`); `sec`
    /// saturates at `i32::MAX`.
    pub fn stamp_parts(&self) -> (i32, u32) {
        let sec = i32::try_from(self.stamp.as_secs()).unwrap_or(i32::MAX);
        (sec, self.stamp.subsec_nanos())
    }
}

/// One run of a step (one ONCE, or one CONTINUOUS iteration).
#[derive(Debug, Clone)]
pub struct StepRun {
    request_id: String,
    step: String,
    started: Duration,
}

impl StepRun {
    /// Start a run at `now`; returns it and its STARTED report.
    pub fn start(request_id: &str, step: &str, now: Duration) -> (Self, Status) {
        let run = Self {
            request_id: request_id.to_string(),
            step: step.to_string(),
            started: now,
        };
        let status = run.report(State::Started, String::new(), now);
        (run, status)
    }

    /// The request this run belongs to.
    pub fn request_id(&self) -> &str {
        &self.request_id
    }

    /// DONE report at `now`.
    pub fn done(&self, now: Duration) -> Status {
        self.done_with(now, "")
    }

    /// DONE report at `now` with `detail` (e.g. the items skipped); an
    /// empty `detail` is the same as [`StepRun::done`].
    pub fn done_with(&self, now: Duration, detail: &str) -> Status {
        self.report(State::Done, detail.to_string(), now)
    }

    /// FAILED report at `now`; an empty `reason` becomes `failed`.
    pub fn failed(&self, now: Duration, reason: &str) -> Status {
        self.report(State::Failed, or_default(reason, "failed"), now)
    }

    /// TIMEOUT report at `now`; an empty `reason` becomes `timeout`.
    pub fn timeout(&self, now: Duration, reason: &str) -> Status {
        self.report(State::Timeout, or_default(reason, "timeout"), now)
    }

    fn report(&self, state: State, detail: String, now: Duration) -> Status {
        // A clock going backwards gives 0; whole ms, saturating at u32::MAX.
        let elapsed = now.saturating_sub(self.started).as_millis();
        Status {
            request_id: self.request_id.clone(),
            step: self.step.clone(),
            state,
            detail,
            duration_ms: u32::try_from(elapsed).unwrap_or(u32::MAX),
            stamp: now,
        }
    }
}

fn or_default(reason: &str, default: &str) -> String {
    if reason.is_empty() { default } else { reason }.to_string()
}
