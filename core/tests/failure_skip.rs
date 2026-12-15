mod common;

use common::*;
use pipeline_scheduler_core::{Action, Outcome, Pipeline, StepState};

fn chain3() -> Pipeline {
    Pipeline::new(P, DEFAULT_TIMEOUT)
        .step("a", &[])
        .step("b", &["a"])
        .step("c", &["b"])
}

#[test]
fn failure_skips_every_downstream_step_then_finishes() {
    let mut s = scheduler(chain3());
    s.handle(run(&[], 0), 0);
    s.handle(status("s-r1", "a", StepState::Started), 0);
    let out = s.handle(failed("s-r1", "a", "no device"), 25);
    assert_eq!(
        out,
        vec![
            Action::Log(rec_detail("s-r1", "a", StepState::Failed, 25, "no device")),
            Action::Log(skipped_after("s-r1", "b", "a")),
            Action::Log(skipped_after("s-r1", "c", "a")),
            Action::Finished {
                request_id: "s-r1".into(),
                outcome: Outcome::Failed
            },
        ]
    );
}

#[test]
fn failure_in_middle_skips_only_what_is_left() {
    let mut s = scheduler(chain3());
    s.handle(run(&[], 0), 0);
    s.handle(status("s-r1", "a", StepState::Done), 10);
    let out = s.handle(failed("s-r1", "b", "crash"), 30);
    assert_eq!(
        logs_in(&out),
        vec![
            rec_detail("s-r1", "b", StepState::Failed, 20, "crash"),
            skipped_after("s-r1", "c", "b"),
        ],
        "a is DONE and is not logged again"
    );
    assert_eq!(finished_in(&out, "s-r1"), vec![Outcome::Failed]);
    assert!(
        !out.iter().any(|a| matches!(a, Action::Command { .. })),
        "{out:?}"
    );
}

#[test]
fn failure_in_a_branch_skips_its_downstream_steps() {
    let mut h = Harness::new(fork_pipeline())
        .script("src", Some(10))
        .script("seg_a", None)
        .script("seg_b", Some(50))
        .script("cmp", Some(5))
        .script("depth", Some(5));
    h.send(run(&[], 0));
    h.advance_to(20);
    let out = h.send(failed("s-r1", "seg_a", "no mask"));

    let log = logs_in(&out);
    assert!(
        log.contains(&skipped_after("s-r1", "cmp", "seg_a")),
        "{log:?}"
    );
    assert!(
        log.contains(&skipped_after("s-r1", "depth", "seg_a")),
        "{log:?}"
    );
    assert!(
        log.iter()
            .all(|r| !(r.state == StepState::Skipped && (r.step == "src" || r.step == "seg_a"))),
        "{log:?}"
    );
    assert_eq!(
        out.last(),
        Some(&Action::Finished {
            request_id: "s-r1".into(),
            outcome: Outcome::Failed
        })
    );
    assert!(
        log.iter().all(|r| r.step != "seg_b"),
        "running sibling is not logged: {log:?}"
    );

    let late = h.advance_to(1000);
    assert!(late.is_empty(), "{late:?}");
    assert!(h
        .log("s-r1")
        .iter()
        .all(|r| r.step != "seg_b" || r.state == StepState::Started));
    assert_eq!(h.command_count("s-r1", "cmp"), 0);
    assert_eq!(h.command_count("s-r1", "depth"), 0);
    assert_eq!(h.finished("s-r1"), vec![Outcome::Failed]);
}

#[test]
fn steps_skipped_for_outputs_are_not_logged_twice() {
    let mut s = scheduler(fork_pipeline());
    s.handle(run(&["3d"], 0), 0);
    s.handle(status("s-r1", "src", StepState::Done), 10);
    let out = s.handle(failed("s-r1", "seg_a", "boom"), 20);
    let log = logs_in(&out);
    assert_eq!(
        log,
        vec![
            rec_detail("s-r1", "seg_a", StepState::Failed, 10, "boom"),
            skipped_after("s-r1", "depth", "seg_a"),
        ]
    );
}

#[test]
fn unrelated_steps_not_commanded_are_skipped_as_request_failed() {
    let p = Pipeline::new(P, DEFAULT_TIMEOUT)
        .step("a", &[])
        .step("b", &[])
        .step("c", &["b"])
        .step("d", &["c"])
        .step("e", &["a"]);
    let mut s = scheduler(p);
    s.handle(run(&[], 0), 0);
    let out = s.handle(failed("s-r1", "a", "boom"), 10);
    assert_eq!(
        out,
        vec![
            Action::Log(rec_detail("s-r1", "a", StepState::Failed, 10, "boom")),
            Action::Log(rec_detail(
                "s-r1",
                "c",
                StepState::Skipped,
                0,
                "request failed"
            )),
            Action::Log(rec_detail(
                "s-r1",
                "d",
                StepState::Skipped,
                0,
                "request failed"
            )),
            Action::Log(skipped_after("s-r1", "e", "a")),
            Action::Finished {
                request_id: "s-r1".into(),
                outcome: Outcome::Failed
            },
        ],
        "b is running and gets no record; others in declaration order"
    );
    assert!(s
        .handle(status("s-r1", "b", StepState::Done), 20)
        .is_empty());
    assert!(s.handle(failed("s-r1", "b", "late"), 30).is_empty());
}
