//! StepStatus content without ROS (issue #2, 第二刀; doc/contract.md 1.3):
//! STARTED / DONE / FAILED / TIMEOUT with request_id, step, detail (reason
//! on FAILED / TIMEOUT), duration_ms since STARTED (0 on STARTED) and stamp.
//! Time is passed in explicitly (a fake clock): `Duration` since the clock's
//! epoch, as the ROS clock gives it.

use std::time::Duration;

use pipeline_scheduler_step::status::{State, Status, StepRun};

const T0: Duration = Duration::from_secs(1_796_745_600);

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

#[test]
fn state_codes_match_step_status_constants() {
    assert_eq!(State::Started.code(), 1);
    assert_eq!(State::Done.code(), 2);
    assert_eq!(State::Failed.code(), 3);
    assert_eq!(State::Timeout.code(), 4);
}

#[test]
fn started_has_zero_duration_and_empty_detail() {
    let (_run, s) = StepRun::start("r-000042", "seg_a", T0);
    assert_eq!(
        s,
        Status {
            request_id: "r-000042".to_string(),
            step: "seg_a".to_string(),
            state: State::Started,
            detail: String::new(),
            duration_ms: 0,
            stamp: T0,
        }
    );
}

#[test]
fn done_reports_elapsed_ms_and_stamp() {
    let (run, _) = StepRun::start("r-1", "seg_a", T0);
    let s = run.done(T0 + ms(1500));
    assert_eq!(s.state, State::Done);
    assert_eq!(s.request_id, "r-1");
    assert_eq!(s.step, "seg_a");
    assert_eq!(s.duration_ms, 1500);
    assert_eq!(s.stamp, T0 + ms(1500));
    assert_eq!(s.detail, "");
}

#[test]
fn duration_truncates_to_whole_ms() {
    let (run, _) = StepRun::start("r-1", "seg_a", T0);
    let s = run.done(T0 + Duration::from_micros(1999));
    assert_eq!(s.duration_ms, 1);
}

#[test]
fn failed_carries_the_reason() {
    let (run, _) = StepRun::start("r-1", "seg_a", T0);
    let s = run.failed(T0 + ms(12), "input 'image' has no message");
    assert_eq!(s.state, State::Failed);
    assert_eq!(s.detail, "input 'image' has no message");
    assert_eq!(s.duration_ms, 12);
    assert_eq!(s.stamp, T0 + ms(12));
}

#[test]
fn timeout_carries_the_reason() {
    let (run, _) = StepRun::start("r-1", "seg_a", T0);
    let s = run.timeout(T0 + ms(3000), "no result within 3000 ms");
    assert_eq!(s.state, State::Timeout);
    assert_eq!(s.detail, "no result within 3000 ms");
    assert_eq!(s.duration_ms, 3000);
}

#[test]
fn clock_going_backwards_gives_zero_duration() {
    let (run, _) = StepRun::start("r-1", "seg_a", T0);
    let s = run.done(T0 - ms(5));
    assert_eq!(s.duration_ms, 0);
    assert_eq!(s.stamp, T0 - ms(5));
}

#[test]
fn duration_saturates_at_u32_max() {
    let (run, _) = StepRun::start("r-1", "seg_a", T0);
    let s = run.done(T0 + ms(u64::from(u32::MAX) + 10));
    assert_eq!(s.duration_ms, u32::MAX);
}

#[test]
fn stamp_splits_into_sec_and_nanosec() {
    let (_run, s) = StepRun::start("r-1", "seg_a", T0 + Duration::from_nanos(500_000_001));
    assert_eq!(s.stamp_parts(), (1_796_745_600, 500_000_001));
}

#[test]
fn each_run_is_independent() {
    // CONTINUOUS: every iteration is its own run under the same request_id.
    let (a, _) = StepRun::start("r-7", "seg_a", T0);
    let (b, _) = StepRun::start("r-7", "seg_a", T0 + ms(100));
    assert_eq!(a.done(T0 + ms(150)).duration_ms, 150);
    assert_eq!(b.done(T0 + ms(150)).duration_ms, 50);
}

#[test]
fn failed_with_empty_reason_still_has_a_detail() {
    let (run, _) = StepRun::start("r-1", "seg_a", T0);
    let s = run.failed(T0 + ms(1), "");
    assert_eq!(s.state, State::Failed);
    assert_eq!(s.detail, "failed");
}
