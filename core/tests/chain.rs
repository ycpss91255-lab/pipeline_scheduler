mod common;

use common::*;
use pipeline_scheduler_core::{Action, Mode, Outcome, StepState};

#[test]
fn run_commands_only_first_step() {
    let mut h = Harness::new(chain_pipeline())
        .script("a", None)
        .script("b", None);
    let out = h.send(run(&[], 0));
    assert!(out.contains(&Action::Command {
        request_id: "s-r1".into(),
        step: "a".into(),
        mode: Mode::Once,
        params: vec![],
        timeout_ms: DEFAULT_TIMEOUT,
        skipped_inputs: vec![],
    }));
    assert_eq!(h.commands("s-r1"), vec!["a"]);
    assert!(h.finished("s-r1").is_empty());
}

#[test]
fn second_step_only_after_first_done() {
    let mut h = Harness::new(chain_pipeline())
        .script("a", Some(30))
        .script("b", None);
    h.send(run(&[], 0));
    h.advance_to(29);
    assert_eq!(h.commands("s-r1"), vec!["a"], "b must wait for a DONE");
    h.advance_to(30);
    assert_eq!(h.commands("s-r1"), vec!["a", "b"]);
    assert!(h.finished("s-r1").is_empty());
}

#[test]
fn chain_completes_with_four_log_records() {
    let mut h = Harness::new(chain_pipeline())
        .script("a", Some(30))
        .script("b", Some(20));
    h.advance_to(100);
    h.send(run(&[], 0));
    h.advance_to(1000);

    assert_eq!(h.commands("s-r1"), vec!["a", "b"]);
    assert_eq!(
        h.log("s-r1"),
        vec![
            rec("s-r1", "a", StepState::Started, 0),
            rec("s-r1", "a", StepState::Done, 30),
            rec("s-r1", "b", StepState::Started, 0),
            rec("s-r1", "b", StepState::Done, 20),
        ]
    );
    assert_eq!(h.finished("s-r1"), vec![Outcome::Completed]);
}

#[test]
fn finished_comes_after_last_log_record() {
    let mut h = Harness::new(chain_pipeline())
        .script("a", Some(5))
        .script("b", Some(5));
    h.send(run(&[], 0));
    h.advance_to(100);
    let last_log = h
        .actions
        .iter()
        .rposition(|(_, a)| matches!(a, Action::Log(_)))
        .expect("log records");
    let fin = h
        .actions
        .iter()
        .position(|(_, a)| matches!(a, Action::Finished { .. }))
        .expect("finished");
    assert!(fin > last_log);
    assert_eq!(h.actions[fin].0, 10, "finishes at the time b reports DONE");
}

#[test]
fn accepted_is_first_action_before_any_command() {
    let mut h = Harness::new(chain_pipeline())
        .script("a", Some(10))
        .script("b", Some(10));
    let out = h.send(run(&[], 0));
    assert_eq!(
        out.first(),
        Some(&Action::Accepted {
            request_id: "s-r1".into()
        }),
        "{out:?}"
    );
    h.advance_to(1000);
    let accepted: Vec<_> = h
        .actions
        .iter()
        .filter(|(_, a)| matches!(a, Action::Accepted { .. }))
        .collect();
    assert_eq!(accepted.len(), 1, "accepted exactly once");
}
