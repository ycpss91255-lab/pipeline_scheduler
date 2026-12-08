//! JSON Lines action log (D44): one core `LogRecord`, plus the pipeline name
//! and a timestamp, per line.

use std::io;

use pipeline_scheduler_core::{LogRecord, StepState};
use serde::{Deserialize, Serialize};

/// A point in time, as builtin_interfaces/Time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    pub sec: i32,
    pub nanosec: u32,
}

/// One action-log line. `state` is written as in StepStatus (`"DONE"`, ...).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogLine {
    pub request_id: String,
    pub pipeline: String,
    pub step: String,
    #[serde(with = "state_name")]
    pub state: StepState,
    pub duration_ms: u64,
    pub detail: String,
    pub stamp: Stamp,
}

impl LogLine {
    pub fn new(record: &LogRecord, pipeline: &str, stamp: Stamp) -> Self {
        Self {
            request_id: record.request_id.clone(),
            pipeline: pipeline.to_string(),
            step: record.step.clone(),
            state: record.state,
            duration_ms: record.duration_ms,
            detail: record.detail.clone(),
            stamp,
        }
    }

    /// One line of JSON, without a newline (newlines in strings are escaped).
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("a LogLine always serializes")
    }

    /// Write the line followed by `\n`.
    pub fn write_to<W: io::Write>(&self, mut out: W) -> io::Result<()> {
        let mut text = self.to_json();
        text.push('\n');
        out.write_all(text.as_bytes())
    }

    /// Read one line back; every field is required.
    pub fn parse(line: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(line)
    }
}

mod state_name {
    use pipeline_scheduler_core::StepState;
    use serde::{de::Error, Deserialize, Deserializer, Serializer};

    const STATES: [StepState; 5] =
        [StepState::Started, StepState::Done, StepState::Failed, StepState::Timeout, StepState::Skipped];

    /// Exhaustive, so a new state cannot be left without a name.
    fn name(state: StepState) -> &'static str {
        match state {
            StepState::Started => "STARTED",
            StepState::Done => "DONE",
            StepState::Failed => "FAILED",
            StepState::Timeout => "TIMEOUT",
            StepState::Skipped => "SKIPPED",
        }
    }

    pub fn serialize<S: Serializer>(state: &StepState, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(name(*state))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<StepState, D::Error> {
        let text = String::deserialize(d)?;
        STATES
            .into_iter()
            .find(|st| name(*st) == text)
            .ok_or_else(|| D::Error::custom(format!("unknown state {text:?}")))
    }
}
