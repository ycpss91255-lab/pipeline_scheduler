//! Optional per-step `timeout_ms` (G5): counted from the step's command; if
//! the step is not DONE by then, the scheduler logs it TIMEOUT and the request
//! ends `TimedOut`; the other steps follow decision (b).
mod common;

use common::*;
use pipeline_scheduler_core::{Event, Outcome, Pipeline, StepOpts, StepState};

/// a (step timeout 100) -> b (step timeout 50); request default 1000
fn timed() -> Pipeline {
    Pipeline::new(P, 1000)
        .step_with("a", &[], StepOpts::new().timeout_ms(100))
        .step_with("b", &["a"], StepOpts::new().timeout_ms(50))
}

#[test]
fn next_deadline_includes_the_step_timeout() {
    let mut s = scheduler(timed());
    s.handle(run(&[], 0), 10); // a commanded at 10
    assert_eq!(s.next_deadline(), Some(110), "a's step deadline comes before the request's 1010");
    s.handle(status("r1", "a", StepState::Done), 40); // b commanded at 40
    assert_eq!(s.next_deadline(), Some(90));
    s.handle(status("r1", "b", StepState::Done), 60);
    assert_eq!(s.next_deadline(), None);
}

#[test]
fn step_not_done_in_time_times_out_the_request() {
    let mut s = scheduler(timed());
    s.handle(run(&[], 0), 0);
    assert!(s.handle(Event::Tick, 99).is_empty());
    let out = s.handle(Event::Tick, 100);
    let log = logs_in(&out);
    assert_eq!(log.len(), 2, "{log:?}");
    assert_eq!(
        (log[0].step.as_str(), log[0].state, log[0].duration_ms),
        ("a", StepState::Timeout, 100),
        "{log:?}"
    );
    assert_eq!((log[1].step.as_str(), log[1].state, log[1].duration_ms), ("b", StepState::Skipped, 0));
    assert_eq!(finished_in(&out, "r1"), vec![Outcome::TimedOut]);
    assert_eq!(s.next_deadline(), None);
}

#[test]
fn step_timeout_counts_from_the_command_not_from_started() {
    let mut s = scheduler(timed());
    s.handle(run(&[], 0), 0);
    s.handle(status("r1", "a", StepState::Started), 60);
    let out = s.handle(Event::Tick, 100);
    assert_eq!(finished_in(&out, "r1"), vec![Outcome::TimedOut], "{out:?}");
    // duration_ms of a scheduler-decided step TIMEOUT also counts from the command
    let a: Vec<_> = logs_in(&out).into_iter().filter(|r| r.step == "a").collect();
    assert_eq!(a.len(), 1, "{out:?}");
    assert_eq!((a[0].state, a[0].duration_ms), (StepState::Timeout, 100));
}

#[test]
fn done_exactly_at_step_deadline_is_too_late() {
    // deadlines are checked before the event is applied
    let mut s = scheduler(timed());
    s.handle(run(&[], 0), 0);
    let out = s.handle(status("r1", "a", StepState::Done), 100);
    assert!(logs_in(&out).iter().all(|r| r.state != StepState::Done), "{out:?}");
    assert_eq!(finished_in(&out, "r1"), vec![Outcome::TimedOut]);
}

#[test]
fn step_done_in_time_keeps_going() {
    let mut h = Harness::new(timed()).script("a", Some(99)).script("b", Some(49));
    h.send(run(&[], 0));
    h.advance_to(1000);
    assert_eq!(h.finished("r1"), vec![Outcome::Completed]);
}

#[test]
fn later_step_timeout_counts_from_its_own_command() {
    // b commanded at 80; its 50 ms run out at 130, well before the request's 1000
    let mut h = Harness::new(timed()).script("a", Some(80)).script("b", None);
    h.send(run(&[], 0));
    h.advance_to(129);
    assert!(h.finished("r1").is_empty());
    h.advance_to(130);
    assert_eq!(h.finished("r1"), vec![Outcome::TimedOut]);
    assert!(h
        .log("r1")
        .iter()
        .any(|r| r.step == "b" && r.state == StepState::Timeout && r.duration_ms == 50));
}

#[test]
fn step_timeout_running_siblings_follow_rule_b() {
    // src -> {slow (timeout 30), other} -> join
    let p = Pipeline::new(P, 1000)
        .step("src", &[])
        .step_with("slow", &["src"], StepOpts::new().timeout_ms(30))
        .step("other", &["src"])
        .step("join", &["slow", "other"]);
    let mut h = Harness::new(p).script("src", Some(10)).script("slow", None).script("other", None);
    h.send(run(&[], 0));
    h.advance_to(40);
    assert_eq!(h.finished("r1"), vec![Outcome::TimedOut]);
    let settled: Vec<_> = h
        .log("r1")
        .into_iter()
        .filter(|r| !matches!(r.state, StepState::Started | StepState::Done))
        .map(|r| (r.step, r.state))
        .collect();
    assert_eq!(
        settled,
        vec![
            ("slow".to_string(), StepState::Timeout),
            ("other".to_string(), StepState::Timeout),
            ("join".to_string(), StepState::Skipped),
        ]
    );
}

#[test]
fn step_without_timeout_only_has_the_request_deadline() {
    let mut s = scheduler(chain_pipeline());
    s.handle(run(&[], 500), 0);
    assert_eq!(s.next_deadline(), Some(500));
}
