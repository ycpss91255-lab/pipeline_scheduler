//! StepStatus both ways, as neutral structs (no ROS types).
//!
//! - Out: `step_status(&LogRecord, Stamp) -> StepStatusMsg` publishes the
//!   action log (D44). State codes follow StepStatus.msg: STARTED=1, DONE=2,
//!   FAILED=3, TIMEOUT=4, SKIPPED=5. `duration_ms` is `uint32` in the
//!   message, so a longer duration is written as `u32::MAX`.
//! - In: `state_from_code(u8) -> Result<StepState, InvalidStateCode>`;
//!   0 (unset) and anything above 5 are errors (the node logs a warning and
//!   ignores the message).

use pipeline_scheduler_app::{state_code, state_from_code, step_status, InvalidStateCode, Stamp, StepStatusMsg};
use pipeline_scheduler_core::{LogRecord, StepState};

const CODES: [(StepState, u8); 5] = [
    (StepState::Started, 1),
    (StepState::Done, 2),
    (StepState::Failed, 3),
    (StepState::Timeout, 4),
    (StepState::Skipped, 5),
];

fn record(state: StepState, duration_ms: u64, detail: &str) -> LogRecord {
    LogRecord { request_id: "r4".into(), step: "cmp".into(), state, duration_ms, detail: detail.into() }
}

const STAMP: Stamp = Stamp { sec: 1_796_745_600, nanosec: 7 };

#[test]
fn state_codes_follow_the_message() {
    for (state, code) in CODES {
        assert_eq!(state_code(state), code, "{state:?}");
    }
}

#[test]
fn log_record_becomes_step_status() {
    assert_eq!(
        step_status(&record(StepState::Skipped, 0, "upstream seg_a failed"), STAMP),
        StepStatusMsg {
            request_id: "r4".into(),
            step: "cmp".into(),
            state: 5,
            detail: "upstream seg_a failed".into(),
            duration_ms: 0,
            stamp: STAMP,
        }
    );
}

#[test]
fn every_state_and_duration_is_carried() {
    for (state, code) in CODES {
        let msg = step_status(&record(state, 1234, ""), STAMP);
        assert_eq!(msg.state, code);
        assert_eq!(msg.duration_ms, 1234);
    }
}

#[test]
fn too_long_duration_saturates_at_u32_max() {
    let msg = step_status(&record(StepState::Timeout, u64::from(u32::MAX) + 10, ""), STAMP);
    assert_eq!(msg.duration_ms, u32::MAX);
}

#[test]
fn received_codes_map_to_states() {
    for (state, code) in CODES {
        assert_eq!(state_from_code(code), Ok(state), "code {code}");
    }
}

#[test]
fn unset_code_is_an_error() {
    assert_eq!(state_from_code(0), Err(InvalidStateCode(0)));
}

#[test]
fn codes_above_5_are_errors() {
    for code in [6u8, 7, 100, u8::MAX] {
        assert_eq!(state_from_code(code), Err(InvalidStateCode(code)));
    }
}

#[test]
fn invalid_code_error_names_the_code() {
    let text = InvalidStateCode(9).to_string();
    assert!(text.contains('9'), "{text}");
}
