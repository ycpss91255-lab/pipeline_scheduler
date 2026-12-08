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
    h.send(run("r1", &[], Some(1000)));
    h.advance_to(999);
    assert!(h.finished("r1").is_empty());
    assert!(h.log("r1").iter().all(|r| r.state != StepState::Timeout));
}

#[test]
fn deadline_marks_unfinished_steps_timeout() {
    let mut h = harness();
    h.send(run("r1", &[], Some(1000)));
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
    h.send(run("r1", &[], Some(1000)));
    h.advance_to(1499);
    assert!(h.finished("r1").is_empty());
    h.advance_to(1500);
    assert_eq!(h.finished("r1"), vec![Outcome::TimedOut]);
}

#[test]
fn late_done_after_timeout_is_ignored() {
    let mut h = harness();
    h.send(run("r1", &[], Some(1000)));
    h.advance_to(1200); // past the deadline
    let n_actions = h.actions.len();

    let out = h.advance_to(3000); // b's DONE arrives at 1500
    assert!(out.is_empty(), "late DONE must not produce actions: {out:?}");
    assert_eq!(h.actions.len(), n_actions);
    assert_eq!(h.finished("r1"), vec![Outcome::TimedOut]);
}

#[test]
fn no_deadline_never_times_out() {
    let mut h = Harness::new(chain_pipeline()).script("a", Some(10)).script("b", None);
    h.send(run("r1", &[], None));
    h.advance_to(1_000_000);
    assert!(h.finished("r1").is_empty());
}
