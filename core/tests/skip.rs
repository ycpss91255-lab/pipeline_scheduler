//! Only run steps needed for the requested outputs; the rest are SKIPPED (D29).
mod common;

use common::*;
use pipeline_scheduler_core::{Action, Outcome, StepState};

fn harness() -> Harness {
    Harness::new(fork_pipeline())
        .script("src", Some(10))
        .script("seg_a", Some(10))
        .script("seg_b", Some(10))
        .script("cmp", Some(10))
        .script("depth", Some(10))
}

#[test]
fn unneeded_step_is_skipped_and_request_completes() {
    let mut h = harness();
    h.send(run("r1", &["2d"], None));
    h.advance_to(1000);

    assert_eq!(h.command_count("r1", "depth"), 0, "depth is not needed for 2d");
    let log = h.log("r1");
    let depth: Vec<_> = log.iter().filter(|r| r.step == "depth").collect();
    assert_eq!(depth.len(), 1);
    assert_eq!(depth[0].state, StepState::Skipped);
    for step in ["src", "seg_a", "seg_b", "cmp"] {
        assert_eq!(h.command_count("r1", step), 1, "{step} is needed for 2d");
        assert!(log.iter().any(|r| r.step == step && r.state == StepState::Done));
    }
    assert_eq!(h.finished("r1"), vec![Outcome::Completed]);
}

#[test]
fn only_3d_skips_the_2d_branch() {
    let mut h = harness();
    h.send(run("r1", &["3d"], None));
    h.advance_to(1000);

    for step in ["seg_b", "cmp"] {
        assert_eq!(h.command_count("r1", step), 0, "{step} not needed for 3d");
        assert!(h
            .log("r1")
            .iter()
            .any(|r| r.step == step && r.state == StepState::Skipped));
    }
    for step in ["src", "seg_a", "depth"] {
        assert_eq!(h.command_count("r1", step), 1);
    }
    assert_eq!(h.finished("r1"), vec![Outcome::Completed]);
}

#[test]
fn empty_outputs_runs_everything() {
    let mut h = harness();
    h.send(run("r1", &[], None));
    h.advance_to(1000);

    for step in ["src", "seg_a", "seg_b", "cmp", "depth"] {
        assert_eq!(h.command_count("r1", step), 1, "{step} must run when outputs is empty");
    }
    assert!(h.log("r1").iter().all(|r| r.state != StepState::Skipped));
    assert_eq!(h.finished("r1"), vec![Outcome::Completed]);
}

#[test]
fn unknown_output_rejects_request_with_reason() {
    let mut h = harness();
    let out = h.send(run("r1", &["2d", "nope"], None));

    let reasons: Vec<_> = out
        .iter()
        .filter_map(|a| match a {
            Action::Rejected { request_id, reason } if request_id == "r1" => Some(reason.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(reasons.len(), 1, "exactly one rejection: {out:?}");
    assert!(reasons[0].contains("nope"), "reason names the bad output: {}", reasons[0]);
    assert!(
        !out.iter().any(|a| matches!(a, Action::Accepted { .. })),
        "a rejected request is not accepted: {out:?}"
    );

    h.advance_to(1000);
    assert!(h.commands("r1").is_empty());
    assert!(h.log("r1").is_empty());
    assert!(h.finished("r1").is_empty());
}
