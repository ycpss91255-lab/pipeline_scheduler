//! The deadline is checked before an event is applied (D30), the clock may
//! go backwards without panicking, and TIMEOUT durations are pinned.
//! These drive the scheduler directly, with no Ticks in between.
mod common;

use common::*;
use pipeline_scheduler_core::{Action, Outcome, StepState};

fn logs(out: &[Action]) -> Vec<pipeline_scheduler_core::LogRecord> {
    out.iter()
        .filter_map(|a| match a {
            Action::Log(r) => Some(r.clone()),
            _ => None,
        })
        .collect()
}

fn has_command(out: &[Action]) -> bool {
    out.iter().any(|a| matches!(a, Action::Command { .. }))
}

fn finished(out: &[Action], request_id: &str) -> Vec<Outcome> {
    out.iter()
        .filter_map(|a| match a {
            Action::Finished { request_id: r, outcome } if r == request_id => Some(outcome.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn done_arriving_after_deadline_without_tick_times_out() {
    let mut s = scheduler(chain_pipeline());
    s.handle(run(&[], 1000), 0);
    s.handle(status("r1", "a", StepState::Started), 0);

    // no Tick between 0 and 1200: the late DONE itself must trigger the deadline
    let out = s.handle(status("r1", "a", StepState::Done), 1200);
    assert!(!has_command(&out), "b must not be commanded after the deadline: {out:?}");
    assert!(
        logs(&out).iter().all(|r| r.state != StepState::Done),
        "the late DONE must not be logged: {out:?}"
    );
    assert!(logs(&out).contains(&rec("r1", "a", StepState::Timeout, 1200)), "{out:?}");
    assert_eq!(finished(&out, "r1"), vec![Outcome::TimedOut]);
}

#[test]
fn done_exactly_at_deadline_times_out() {
    let mut s = scheduler(chain_pipeline());
    s.handle(run(&[], 1000), 0);
    s.handle(status("r1", "a", StepState::Started), 0);

    let out = s.handle(status("r1", "a", StepState::Done), 1000);
    assert!(!has_command(&out), "{out:?}");
    assert!(logs(&out).iter().all(|r| r.state != StepState::Done), "{out:?}");
    assert_eq!(finished(&out, "r1"), vec![Outcome::TimedOut]);
}

#[test]
fn last_done_after_deadline_does_not_complete_request() {
    let mut s = scheduler(chain_pipeline());
    s.handle(run(&[], 1000), 0);
    s.handle(status("r1", "a", StepState::Started), 0);
    s.handle(status("r1", "a", StepState::Done), 10);
    s.handle(status("r1", "b", StepState::Started), 10);

    let out = s.handle(status("r1", "b", StepState::Done), 1200);
    assert_eq!(finished(&out, "r1"), vec![Outcome::TimedOut], "{out:?}");
    assert!(logs(&out).contains(&rec("r1", "b", StepState::Timeout, 1190)), "{out:?}");
}

#[test]
fn done_just_before_deadline_still_counts() {
    let mut s = scheduler(chain_pipeline());
    s.handle(run(&[], 1000), 0);
    s.handle(status("r1", "a", StepState::Started), 0);
    let out = s.handle(status("r1", "a", StepState::Done), 999);
    assert!(logs(&out).contains(&rec("r1", "a", StepState::Done, 999)));
    assert!(has_command(&out));
    assert!(finished(&out, "r1").is_empty());
}

#[test]
fn clock_going_backwards_does_not_panic_and_counts_zero() {
    let mut s = scheduler(chain_pipeline());
    s.handle(run(&[], 0), 100);
    s.handle(status("r1", "a", StepState::Started), 100);
    let out = s.handle(status("r1", "a", StepState::Done), 50);
    assert!(logs(&out).contains(&rec("r1", "a", StepState::Done, 0)), "{out:?}");
}

#[test]
fn clock_going_backwards_before_deadline_does_not_panic() {
    let mut s = scheduler(chain_pipeline());
    s.handle(run(&[], 1000), 500);
    s.handle(status("r1", "a", StepState::Started), 500);
    let out = s.handle(pipeline_scheduler_core::Event::Tick, 0);
    assert!(finished(&out, "r1").is_empty(), "{out:?}");
    // timing out with a step whose STARTED is "in the future" must not panic either
    let out = s.handle(pipeline_scheduler_core::Event::Tick, 1500);
    assert_eq!(finished(&out, "r1"), vec![Outcome::TimedOut]);
}

#[test]
fn timeout_running_vs_never_commanded() {
    let mut s = scheduler(chain_pipeline());
    s.handle(run(&[], 1000), 0);
    // a is commanded at 0 but only reports STARTED at 100
    s.handle(status("r1", "a", StepState::Started), 100);
    let out = s.handle(pipeline_scheduler_core::Event::Tick, 1000);
    let l = logs(&out);
    assert!(l.contains(&rec("r1", "a", StepState::Timeout, 900)), "running: now - STARTED: {l:?}");
    assert!(
        l.iter().any(|r| r.step == "b" && r.state == StepState::Skipped && r.duration_ms == 0),
        "never commanded: SKIPPED, 0 (decision (b)): {l:?}"
    );
    assert!(l.iter().all(|r| !(r.step == "b" && r.state == StepState::Timeout)), "{l:?}");
    assert_eq!(finished(&out, "r1"), vec![Outcome::TimedOut]);
}
