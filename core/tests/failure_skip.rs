//! Decision (a): a FAILED step ends the request at once; every needed step
//! downstream of it that was not commanded is logged SKIPPED with detail
//! `upstream <step> failed`; every other step not yet commanded is SKIPPED
//! with detail `request failed`. Steps already commanded and still running in
//! another branch get no record, and their later reports are ignored.
mod common;

use common::*;
use pipeline_scheduler_core::{Action, Outcome, Pipeline, StepState};

/// a -> b -> c
fn chain3() -> Pipeline {
    Pipeline::new(P, DEFAULT_TIMEOUT).step("a", &[]).step("b", &["a"]).step("c", &["b"])
}

#[test]
fn failure_skips_every_downstream_step_then_finishes() {
    let mut s = scheduler(chain3());
    s.handle(run(&[], 0), 0);
    s.handle(status("r1", "a", StepState::Started), 0);
    let out = s.handle(failed("r1", "a", "no device"), 25);
    assert_eq!(
        out,
        vec![
            Action::Log(rec_detail("r1", "a", StepState::Failed, 25, "no device")),
            Action::Log(skipped_after("r1", "b", "a")),
            Action::Log(skipped_after("r1", "c", "a")),
            Action::Finished { request_id: "r1".into(), outcome: Outcome::Failed },
        ]
    );
}

#[test]
fn failure_in_middle_skips_only_what_is_left() {
    let mut s = scheduler(chain3());
    s.handle(run(&[], 0), 0);
    s.handle(status("r1", "a", StepState::Done), 10);
    let out = s.handle(failed("r1", "b", "crash"), 30);
    assert_eq!(
        logs_in(&out),
        vec![
            rec_detail("r1", "b", StepState::Failed, 20, "crash"),
            skipped_after("r1", "c", "b"),
        ],
        "a is DONE and is not logged again"
    );
    assert_eq!(finished_in(&out, "r1"), vec![Outcome::Failed]);
    assert!(!out.iter().any(|a| matches!(a, Action::Command { .. })), "{out:?}");
}

#[test]
fn failure_in_a_branch_skips_its_downstream_steps() {
    // src -> {seg_a, seg_b} -> cmp ; seg_a -> depth. seg_a fails while seg_b runs.
    let mut h = Harness::new(fork_pipeline())
        .script("src", Some(10))
        .script("seg_a", None)
        .script("seg_b", Some(50))
        .script("cmp", Some(5))
        .script("depth", Some(5));
    h.send(run(&[], 0));
    h.advance_to(20);
    let out = h.send(failed("r1", "seg_a", "no mask"));

    let log = logs_in(&out);
    assert!(log.contains(&skipped_after("r1", "cmp", "seg_a")), "{log:?}");
    assert!(log.contains(&skipped_after("r1", "depth", "seg_a")), "{log:?}");
    assert!(
        log.iter().all(|r| !(r.state == StepState::Skipped && (r.step == "src" || r.step == "seg_a"))),
        "{log:?}"
    );
    assert_eq!(out.last(), Some(&Action::Finished { request_id: "r1".into(), outcome: Outcome::Failed }));
    assert!(log.iter().all(|r| r.step != "seg_b"), "running sibling is not logged: {log:?}");

    let late = h.advance_to(1000); // seg_b's DONE arrives at 60
    assert!(late.is_empty(), "{late:?}");
    assert!(h.log("r1").iter().all(|r| r.step != "seg_b" || r.state == StepState::Started));
    assert_eq!(h.command_count("r1", "cmp"), 0);
    assert_eq!(h.command_count("r1", "depth"), 0);
    assert_eq!(h.finished("r1"), vec![Outcome::Failed]);
}

#[test]
fn steps_skipped_for_outputs_are_not_logged_twice() {
    // only 3d: seg_b and cmp are SKIPPED on arrival (D29); seg_a then fails
    let mut s = scheduler(fork_pipeline());
    s.handle(run(&["3d"], 0), 0);
    s.handle(status("r1", "src", StepState::Done), 10);
    let out = s.handle(failed("r1", "seg_a", "boom"), 20);
    let log = logs_in(&out);
    assert_eq!(
        log,
        vec![
            rec_detail("r1", "seg_a", StepState::Failed, 10, "boom"),
            skipped_after("r1", "depth", "seg_a"),
        ]
    );
}

#[test]
fn unrelated_steps_not_commanded_are_skipped_as_request_failed() {
    // a and b start together; c <- b ; d <- c ; e <- a. a fails while b runs.
    let p = Pipeline::new(P, DEFAULT_TIMEOUT)
        .step("a", &[])
        .step("b", &[])
        .step("c", &["b"])
        .step("d", &["c"])
        .step("e", &["a"]);
    let mut s = scheduler(p);
    s.handle(run(&[], 0), 0);
    let out = s.handle(failed("r1", "a", "boom"), 10);
    assert_eq!(
        out,
        vec![
            Action::Log(rec_detail("r1", "a", StepState::Failed, 10, "boom")),
            Action::Log(rec_detail("r1", "c", StepState::Skipped, 0, "request failed")),
            Action::Log(rec_detail("r1", "d", StepState::Skipped, 0, "request failed")),
            Action::Log(skipped_after("r1", "e", "a")),
            Action::Finished { request_id: "r1".into(), outcome: Outcome::Failed },
        ],
        "b is running and gets no record; others in declaration order"
    );
    // b's later reports are ignored
    assert!(s.handle(status("r1", "b", StepState::Done), 20).is_empty());
    assert!(s.handle(failed("r1", "b", "late"), 30).is_empty());
}
