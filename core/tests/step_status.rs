//! Duplicate STARTED and FAILED handling.
mod common;

use common::*;
use pipeline_scheduler_core::{Action, LogRecord, Outcome, StepState};

#[test]
fn duplicate_started_is_ignored() {
    let mut s = scheduler(chain_pipeline());
    s.handle(run(&[], 0), 0);
    s.handle(status("r1", "a", StepState::Started), 0);
    let out = s.handle(status("r1", "a", StepState::Started), 20);
    assert!(out.is_empty(), "second STARTED must not log: {out:?}");
    let out = s.handle(status("r1", "a", StepState::Done), 30);
    assert!(
        out.contains(&Action::Log(rec("r1", "a", StepState::Done, 30))),
        "duration counts from the first STARTED: {out:?}"
    );
}

#[test]
fn failed_step_logs_detail_skips_downstream_and_finishes_request() {
    let mut s = scheduler(chain_pipeline());
    s.handle(run(&[], 0), 0);
    s.handle(status("r1", "a", StepState::Started), 10);
    let out = s.handle(failed("r1", "a", "camera unplugged"), 50);

    assert_eq!(
        out,
        vec![
            Action::Log(LogRecord {
                request_id: "r1".into(),
                step: "a".into(),
                state: StepState::Failed,
                duration_ms: 40,
                detail: "camera unplugged".into(),
            }),
            Action::Log(skipped_after("r1", "b", "a")),
            Action::Finished {
                request_id: "r1".into(),
                outcome: Outcome::Failed,
            },
        ]
    );
}

#[test]
fn statuses_after_failure_are_ignored() {
    let mut s = scheduler(chain_pipeline());
    s.handle(run(&[], 1000), 0);
    s.handle(status("r1", "a", StepState::Started), 0);
    s.handle(failed("r1", "a", "boom"), 10);

    assert!(s.handle(status("r1", "a", StepState::Done), 20).is_empty());
    assert!(s.handle(status("r1", "b", StepState::Started), 20).is_empty());
    assert!(s.handle(status("r1", "b", StepState::Done), 30).is_empty());
    assert!(s.handle(failed("r1", "a", "again"), 40).is_empty());
    // a failed request no longer has a deadline to hit
    assert!(s.handle(pipeline_scheduler_core::Event::Tick, 5000).is_empty());
}

#[test]
fn failure_in_one_branch_stops_downstream() {
    let mut h = Harness::new(fork_pipeline())
        .script("src", Some(10))
        .script("seg_a", None) // fails by hand below
        .script("seg_b", Some(50)) // DONE at 60, after the failure
        .script("cmp", Some(5))
        .script("depth", Some(5));
    h.send(run(&[], 0));
    h.advance_to(20);
    let out = h.send(failed("r1", "seg_a", "no mask"));
    assert!(out.contains(&Action::Finished {
        request_id: "r1".into(),
        outcome: Outcome::Failed,
    }));

    assert!(
        !out.iter().any(|a| matches!(a, Action::Log(r) if r.step == "seg_b")),
        "running sibling gets no record: {out:?}"
    );
    let late = h.advance_to(1000); // seg_b's DONE arrives at 60
    assert!(late.is_empty(), "{late:?}");
    for step in ["cmp", "depth"] {
        assert_eq!(h.command_count("r1", step), 0, "{step} is downstream of the failure");
    }
    assert_eq!(h.finished("r1"), vec![Outcome::Failed]);
}

#[test]
fn failure_does_not_affect_other_requests() {
    let mut h = Harness::new(chain_pipeline())
        .script_for("r1", "a", None)
        .script_for("r2", "a", Some(10))
        .script_for("r2", "b", Some(10));
    h.send(run(&[], 0));
    h.send(run(&[], 0));
    h.send(failed("r1", "a", "boom"));
    h.advance_to(1000);
    assert_eq!(h.finished("r1"), vec![Outcome::Failed]);
    assert_eq!(h.finished("r2"), vec![Outcome::Completed]);
    assert_eq!(h.commands("r2"), vec!["a", "b"]);
}
