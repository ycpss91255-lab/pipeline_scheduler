//! Input pairing (#2): every Command carries `timeout_ms`, how long the step
//! may take = min(the step's own `timeout_ms` if set, the request's time
//! left = its deadline - now), computed when the command is sent. A module
//! waits for its paired inputs at most that long. It is always > 0: at the
//! deadline the core times the request out before commanding anything.
mod common;

use common::*;
use pipeline_scheduler_core::{Action, Pipeline, StepOpts, StepState};

/// (step, timeout_ms) of every Command in `out`.
fn timeouts(out: &[Action]) -> Vec<(String, u64)> {
    out.iter()
        .filter_map(|a| match a {
            Action::Command { step, timeout_ms, .. } => Some((step.clone(), *timeout_ms)),
            _ => None,
        })
        .collect()
}

fn t(step: &str, ms: u64) -> (String, u64) {
    (step.to_string(), ms)
}

#[test]
fn without_a_step_timeout_it_is_the_requests_time_left() {
    // a -> b, request default 1000
    let mut s = scheduler(Pipeline::new(P, 1000).step("a", &[]).step("b", &["a"]));
    assert_eq!(timeouts(&s.handle(run(&[], 0), 10)), vec![t("a", 1000)]);
    // deadline 1010; b commanded at 400
    assert_eq!(timeouts(&s.handle(status("r1", "a", StepState::Done), 400)), vec![t("b", 610)]);
}

#[test]
fn a_shorter_step_timeout_wins() {
    let p = Pipeline::new(P, 1000)
        .step_with("a", &[], StepOpts::new().timeout_ms(100))
        .step_with("b", &["a"], StepOpts::new().timeout_ms(50));
    let mut s = scheduler(p);
    assert_eq!(timeouts(&s.handle(run(&[], 0), 10)), vec![t("a", 100)]);
    assert_eq!(timeouts(&s.handle(status("r1", "a", StepState::Done), 60)), vec![t("b", 50)]);
}

#[test]
fn a_shorter_time_left_wins_over_the_step_timeout() {
    // b's own limit is 800, but only 700 of the request's 1000 are left
    let p = Pipeline::new(P, 1000)
        .step("a", &[])
        .step_with("b", &["a"], StepOpts::new().timeout_ms(800));
    let mut s = scheduler(p);
    s.handle(run(&[], 0), 0);
    assert_eq!(timeouts(&s.handle(status("r1", "a", StepState::Done), 300)), vec![t("b", 700)]);
}

#[test]
fn the_runs_deadline_ms_counts_as_the_request_time() {
    let p = Pipeline::new(P, 1000).step_with("a", &[], StepOpts::new().timeout_ms(800));
    let mut s = scheduler(p);
    assert_eq!(timeouts(&s.handle(run(&[], 250), 0)), vec![t("a", 250)]);
}

#[test]
fn parallel_steps_each_get_their_own() {
    // src -> {seg_a (timeout 100), seg_b}; request 1000
    let p = Pipeline::new(P, 1000)
        .step("src", &[])
        .step_with("seg_a", &["src"], StepOpts::new().timeout_ms(100))
        .step("seg_b", &["src"]);
    let mut s = scheduler(p);
    s.handle(run(&[], 0), 0);
    assert_eq!(
        timeouts(&s.handle(status("r1", "src", StepState::Done), 200)),
        vec![t("seg_a", 100), t("seg_b", 800)]
    );
}

#[test]
fn it_is_never_zero() {
    // b would be commanded exactly at the deadline: the request times out instead
    let mut s = scheduler(Pipeline::new(P, 1000).step("a", &[]).step("b", &["a"]));
    s.handle(run(&[], 0), 0);
    let out = s.handle(status("r1", "a", StepState::Done), 1000);
    assert!(timeouts(&out).is_empty(), "no command at the deadline: {out:?}");
    let out = {
        let mut s = scheduler(Pipeline::new(P, 1000).step("a", &[]).step("b", &["a"]));
        s.handle(run(&[], 0), 0);
        s.handle(status("r1", "a", StepState::Done), 999)
    };
    assert_eq!(timeouts(&out), vec![t("b", 1)]);
}
