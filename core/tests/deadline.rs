//! Request deadline (D30).
mod common;

use common::*;
use pipeline_scheduler_core::{Outcome, StepState};

fn harness() -> Harness {
    // a DONE at 10; b answers STARTED but its DONE only arrives at 1500 (too late)
    Harness::new(chain_pipeline()).script("a", Some(10)).script("b", Some(1490))
}

#[test]
fn no_timeout_before_deadline() {
    let mut h = harness();
    h.send(run(&[], 1000));
    h.advance_to(999);
    assert!(h.finished("r1").is_empty());
    assert!(h.log("r1").iter().all(|r| r.state != StepState::Timeout));
}

#[test]
fn deadline_marks_unfinished_steps_timeout() {
    let mut h = harness();
    h.send(run(&[], 1000));
    h.advance_to(999);
    h.advance_to(1000);

    assert_eq!(h.finished("r1"), vec![Outcome::TimedOut]);
    let log = h.log("r1");
    assert!(log.iter().any(|r| r.step == "b" && r.state == StepState::Timeout));
    assert!(
        log.iter().all(|r| !(r.step == "a" && r.state == StepState::Timeout)),
        "a already DONE, must not be marked TIMEOUT"
    );
}

#[test]
fn deadline_counts_from_request_arrival() {
    let mut h = harness();
    h.advance_to(500);
    h.send(run(&[], 1000));
    h.advance_to(1499);
    assert!(h.finished("r1").is_empty());
    h.advance_to(1500);
    assert_eq!(h.finished("r1"), vec![Outcome::TimedOut]);
}

#[test]
fn late_done_after_timeout_is_ignored() {
    let mut h = harness();
    h.send(run(&[], 1000));
    h.advance_to(1200); // past the deadline
    let n_actions = h.actions.len();

    let out = h.advance_to(3000); // b's DONE arrives at 1500
    assert!(out.is_empty(), "late DONE must not produce actions: {out:?}");
    assert_eq!(h.actions.len(), n_actions);
    assert_eq!(h.finished("r1"), vec![Outcome::TimedOut]);
}

#[test]
fn zero_deadline_uses_pipeline_timeout() {
    // decision (c)/(g): deadline_ms = 0 means `[pipeline] timeout_ms`; no request hangs forever
    let p = pipeline_scheduler_core::Pipeline::new(P, 300).step("a", &[]).step("b", &["a"]);
    let mut h = Harness::new(p).script("a", Some(10)).script("b", None);
    h.advance_to(50);
    h.send(run(&[], 0));
    h.advance_to(349);
    assert!(h.finished("r1").is_empty());
    h.advance_to(350);
    assert_eq!(h.finished("r1"), vec![Outcome::TimedOut]);
    assert!(h.log("r1").contains(&rec("r1", "b", StepState::Timeout, 340)));
}

#[test]
fn explicit_deadline_overrides_pipeline_timeout() {
    let p = pipeline_scheduler_core::Pipeline::new(P, 300).step("a", &[]).step("b", &["a"]);
    let mut h = Harness::new(p).script("a", Some(10)).script("b", Some(490));
    h.send(run(&[], 1000));
    h.advance_to(2000);
    assert_eq!(h.finished("r1"), vec![Outcome::Completed], "longer than the default is allowed");
}

#[test]
fn request_timeout_logs_running_timeout_and_never_commanded_skipped() {
    // decision (b), fork: src DONE at 10; seg_a DONE at 20; seg_b and depth still running;
    // cmp never commanded
    let mut h = Harness::new(fork_pipeline())
        .script("src", Some(10))
        .script("seg_a", Some(10))
        .script("seg_b", None)
        .script("depth", None)
        .script("cmp", Some(5));
    h.send(run(&[], 100));
    h.advance_to(100);
    assert_eq!(h.finished("r1"), vec![Outcome::TimedOut]);
    let log = h.log("r1");
    let settled: Vec<_> = log
        .iter()
        .filter(|r| !matches!(r.state, StepState::Started | StepState::Done))
        .map(|r| (r.step.as_str(), r.state, r.duration_ms))
        .collect();
    assert_eq!(
        settled,
        vec![
            ("seg_b", StepState::Timeout, 90),
            ("cmp", StepState::Skipped, 0),
            ("depth", StepState::Timeout, 80),
        ],
        "in pipeline declaration order: {log:?}"
    );
}
