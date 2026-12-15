mod common;

use common::*;
use pipeline_scheduler_core::{Action, Event, LogRecord, Outcome, StepState, StepStatus};

fn module_status(request_id: &str, step: &str, state: StepState, detail: &str) -> Event {
    Event::Status(StepStatus {
        request_id: request_id.into(),
        step: step.into(),
        state,
        detail: detail.into(),
    })
}

fn log_action(step: &str, state: StepState, duration_ms: u64, detail: &str) -> Action {
    Action::Log(LogRecord {
        request_id: "s-r1".into(),
        step: step.into(),
        state,
        duration_ms,
        detail: detail.into(),
    })
}

fn finished_failed() -> Action {
    Action::Finished {
        request_id: "s-r1".into(),
        outcome: Outcome::Failed,
    }
}

#[test]
fn failed_before_started_counts_from_command() {
    let mut s = scheduler(chain_pipeline());
    s.handle(run(&[], 0), 100);
    let out = s.handle(failed("s-r1", "a", "no device"), 130);
    assert_eq!(
        out,
        vec![
            log_action("a", StepState::Failed, 30, "no device"),
            Action::Log(skipped_after("s-r1", "b", "a")),
            finished_failed(),
        ]
    );
}

#[test]
fn failed_before_started_on_later_step_counts_from_its_command() {
    let mut s = scheduler(chain_pipeline());
    s.handle(run(&[], 0), 0);
    s.handle(status("s-r1", "a", StepState::Started), 0);
    s.handle(status("s-r1", "a", StepState::Done), 10);
    let out = s.handle(failed("s-r1", "b", "crash"), 70);
    assert_eq!(
        out,
        vec![
            log_action("b", StepState::Failed, 60, "crash"),
            finished_failed()
        ]
    );
}

#[test]
fn failed_for_never_commanded_step_is_ignored() {
    let mut s = scheduler(chain_pipeline());
    s.handle(run(&[], 0), 0);
    let out = s.handle(failed("s-r1", "b", "not my turn"), 5);
    assert!(out.is_empty(), "{out:?}");

    s.handle(status("s-r1", "a", StepState::Done), 10);
    let out = s.handle(status("s-r1", "b", StepState::Done), 20);
    assert!(
        out.contains(&Action::Finished {
            request_id: "s-r1".into(),
            outcome: Outcome::Completed
        }),
        "request continues normally: {out:?}"
    );
}

#[test]
fn module_timeout_fails_the_request() {
    let mut s = scheduler(chain_pipeline());
    s.handle(run(&[], 0), 0);
    s.handle(status("s-r1", "a", StepState::Started), 0);
    let out = s.handle(
        module_status("s-r1", "a", StepState::Timeout, "seg queue timeout"),
        300,
    );
    assert_eq!(
        out,
        vec![
            log_action("a", StepState::Timeout, 300, "seg queue timeout"),
            Action::Log(rec_detail(
                "s-r1",
                "b",
                StepState::Skipped,
                0,
                "upstream a timed out"
            )),
            finished_failed(),
        ]
    );
    assert!(s
        .handle(status("s-r1", "a", StepState::Done), 310)
        .is_empty());
    assert!(s
        .handle(status("s-r1", "b", StepState::Done), 320)
        .is_empty());
}

#[test]
fn module_timeout_stops_downstream_branches() {
    let mut h = Harness::new(fork_pipeline())
        .script("src", Some(10))
        .script("seg_a", None)
        .script("seg_b", Some(50))
        .script("cmp", Some(5))
        .script("depth", Some(5));
    h.send(run(&[], 0));
    h.advance_to(20);
    h.send(module_status("s-r1", "seg_a", StepState::Timeout, "slow"));
    let log = h.log("s-r1");
    for step in ["cmp", "depth"] {
        assert!(
            log.contains(&rec_detail(
                "s-r1",
                step,
                StepState::Skipped,
                0,
                "upstream seg_a timed out"
            )),
            "{step}: {log:?}"
        );
    }
    let late = h.advance_to(1000);
    assert!(late.is_empty(), "{late:?}");
    assert_eq!(h.command_count("s-r1", "cmp"), 0);
    assert_eq!(h.command_count("s-r1", "depth"), 0);
    assert_eq!(h.finished("s-r1"), vec![Outcome::Failed]);
}

#[test]
fn module_skipped_is_ignored() {
    let mut s = scheduler(chain_pipeline());
    s.handle(run(&[], 0), 0);
    s.handle(status("s-r1", "a", StepState::Started), 0);
    let out = s.handle(
        module_status("s-r1", "a", StepState::Skipped, "nothing to do"),
        5,
    );
    assert!(out.is_empty(), "{out:?}");
    let out = s.handle(status("s-r1", "a", StepState::Done), 30);
    assert!(
        out.contains(&Action::Log(rec("s-r1", "a", StepState::Done, 30))),
        "{out:?}"
    );
    assert!(out
        .iter()
        .any(|a| matches!(a, Action::Command { step, .. } if step == "b")));
}

#[test]
fn done_with_detail_keeps_the_detail_in_the_log() {
    let mut s = scheduler(chain_pipeline());
    s.handle(run(&[], 0), 0);
    s.handle(status("s-r1", "a", StepState::Started), 0);
    let out = s.handle(
        module_status("s-r1", "a", StepState::Done, "skipped: x"),
        40,
    );
    assert!(
        out.contains(&log_action("a", StepState::Done, 40, "skipped: x")),
        "DONE record carries the module's detail: {out:?}"
    );
}

#[test]
fn done_without_detail_logs_empty_detail() {
    let mut s = scheduler(chain_pipeline());
    s.handle(run(&[], 0), 0);
    s.handle(status("s-r1", "a", StepState::Started), 0);
    let out = s.handle(module_status("s-r1", "a", StepState::Done, ""), 40);
    assert!(
        out.contains(&log_action("a", StepState::Done, 40, "")),
        "{out:?}"
    );
}
