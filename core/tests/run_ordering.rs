//! Action order on Run, and a deadline that has already passed on arrival.
mod common;

use common::*;
use pipeline_scheduler_core::{Action, Mode, StepState};

#[test]
fn accepted_then_skipped_logs_then_commands() {
    let mut s = scheduler(fork_pipeline());
    let out = s.handle(run(&["3d"], 0), 0); // seg_b, cmp skipped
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
fn zero_deadline_is_not_an_immediate_timeout() {
    // deadline_ms = 0 now means "pipeline default", not "already expired"
    let mut s = scheduler(chain_pipeline());
    let out = s.handle(run(&[], 0), 500);
    assert_eq!(
        out,
        vec![
            Action::Accepted { request_id: "r1".into() },
            Action::Command {
                request_id: "r1".into(),
                step: "a".into(),
                mode: Mode::Once,
                params: vec![],
                timeout_ms: DEFAULT_TIMEOUT,
            },
        ]
    );
    assert!(finished_in(&s.handle(status("r1", "a", StepState::Done), 600), "r1").is_empty());
}
