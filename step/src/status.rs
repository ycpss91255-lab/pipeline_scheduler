use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Started,
    Done,
    Failed,
    Timeout,
}

impl State {
    pub fn code(self) -> u8 {
        match self {
            State::Started => 1,
            State::Done => 2,
            State::Failed => 3,
            State::Timeout => 4,
        }
    }
}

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
    pub fn stamp_parts(&self) -> (i32, u32) {
        let sec = i32::try_from(self.stamp.as_secs()).unwrap_or(i32::MAX);
        (sec, self.stamp.subsec_nanos())
    }
}

#[derive(Debug, Clone)]
pub struct StepRun {
    request_id: String,
    step: String,
    started: Duration,
}

impl StepRun {
    pub fn start(request_id: &str, step: &str, now: Duration) -> (Self, Status) {
        let run = Self {
            request_id: request_id.to_string(),
            step: step.to_string(),
            started: now,
        };
        let status = run.report(State::Started, String::new(), now);
        (run, status)
    }

    pub fn request_id(&self) -> &str {
        &self.request_id
    }

    pub fn done(&self, now: Duration) -> Status {
        self.done_with(now, "")
    }

    pub fn done_with(&self, now: Duration, detail: &str) -> Status {
        self.report(State::Done, detail.to_string(), now)
    }

    pub fn failed(&self, now: Duration, reason: &str) -> Status {
        self.report(State::Failed, or_default(reason, "failed"), now)
    }

    pub fn timeout(&self, now: Duration, reason: &str) -> Status {
        self.report(State::Timeout, or_default(reason, "timeout"), now)
    }

    fn report(&self, state: State, detail: String, now: Duration) -> Status {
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
