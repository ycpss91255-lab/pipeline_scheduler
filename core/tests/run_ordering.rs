//! Action order on Run, and a deadline that has already passed on arrival.
mod common;

use common::*;
use pipeline_scheduler_core::{Action, Outcome, StepState};

#[test]
fn accepted_then_skipped_logs_then_commands() {
    let mut s = scheduler(fork_pipeline());
    let out = s.handle(run("r1", &["3d"], None), 0); // seg_b, cmp skipped
    assert_eq!(out[0], Action::Accepted { request_id: "r1".into() }, "{out:?}");

    let skipped: Vec<usize> = out
        .iter()
        .enumerate()
        .filter(|(_, a)| matches!(a, Action::Log(r) if r.state == StepState::Skipped))
        .map(|(i, _)| i)
        .collect();
    let commands: Vec<usize> = out
        .iter()
        .enumerate()
        .filter(|(_, a)| matches!(a, Action::Command { .. }))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(skipped.len(), 2, "{out:?}");
    assert_eq!(commands.len(), 1, "{out:?}");
    assert!(skipped.iter().all(|&i| i < commands[0]), "SKIPPED logs before commands: {out:?}");
    assert_eq!(out.len(), 4, "nothing else: {out:?}");
}

#[test]
fn zero_deadline_times_out_without_any_command() {
    let mut s = scheduler(chain_pipeline());
    let out = s.handle(run("r1", &[], Some(0)), 500);
    assert_eq!(
        out,
        vec![
            Action::Accepted { request_id: "r1".into() },
            Action::Log(rec("r1", "a", StepState::Timeout, 0)),
            Action::Log(rec("r1", "b", StepState::Timeout, 0)),
            Action::Finished { request_id: "r1".into(), outcome: Outcome::TimedOut },
        ]
    );
    // the request is gone: nothing more happens
    assert!(s.handle(status("r1", "a", StepState::Started), 500).is_empty());
    assert!(s.handle(pipeline_scheduler_core::Event::Tick, 10_000).is_empty());
}

#[test]
fn zero_deadline_does_not_disturb_other_requests() {
    let mut h = Harness::new(chain_pipeline()).script("a", Some(10)).script("b", Some(10));
    h.send(run("r1", &[], None));
    h.send(run("r2", &[], Some(0)));
    h.advance_to(1000);
    assert!(h.commands("r2").is_empty());
    assert_eq!(h.finished("r2"), vec![Outcome::TimedOut]);
    assert_eq!(h.finished("r1"), vec![Outcome::Completed]);
}
