mod common;

use common::*;
use pipeline_scheduler_core::{Action, Pipeline, StepOpts, StepState};

fn timeouts(out: &[Action]) -> Vec<(String, u64)> {
    out.iter()
        .filter_map(|a| match a {
            Action::Command {
                step, timeout_ms, ..
            } => Some((step.clone(), *timeout_ms)),
            _ => None,
        })
        .collect()
}

fn t(step: &str, ms: u64) -> (String, u64) {
    (step.to_string(), ms)
}

#[test]
fn without_a_step_timeout_it_is_the_requests_time_left() {
    let mut s = scheduler(Pipeline::new(P, 1000).step("a", &[]).step("b", &["a"]));
    assert_eq!(timeouts(&s.handle(run(&[], 0), 10)), vec![t("a", 1000)]);
    assert_eq!(
        timeouts(&s.handle(status("s-r1", "a", StepState::Done), 400)),
        vec![t("b", 610)]
    );
}

#[test]
fn a_shorter_step_timeout_wins() {
    let p = Pipeline::new(P, 1000)
        .step_with("a", &[], StepOpts::new().timeout_ms(100))
        .step_with("b", &["a"], StepOpts::new().timeout_ms(50));
    let mut s = scheduler(p);
    assert_eq!(timeouts(&s.handle(run(&[], 0), 10)), vec![t("a", 100)]);
    assert_eq!(
        timeouts(&s.handle(status("s-r1", "a", StepState::Done), 60)),
        vec![t("b", 50)]
    );
}

#[test]
fn a_shorter_time_left_wins_over_the_step_timeout() {
    let p = Pipeline::new(P, 1000).step("a", &[]).step_with(
        "b",
        &["a"],
        StepOpts::new().timeout_ms(800),
    );
    let mut s = scheduler(p);
    s.handle(run(&[], 0), 0);
    assert_eq!(
        timeouts(&s.handle(status("s-r1", "a", StepState::Done), 300)),
        vec![t("b", 700)]
    );
}

#[test]
fn the_runs_deadline_ms_counts_as_the_request_time() {
    let p = Pipeline::new(P, 1000).step_with("a", &[], StepOpts::new().timeout_ms(800));
    let mut s = scheduler(p);
    assert_eq!(timeouts(&s.handle(run(&[], 250), 0)), vec![t("a", 250)]);
}

#[test]
fn parallel_steps_each_get_their_own() {
    let p = Pipeline::new(P, 1000)
        .step("src", &[])
        .step_with("seg_a", &["src"], StepOpts::new().timeout_ms(100))
        .step("seg_b", &["src"]);
    let mut s = scheduler(p);
    s.handle(run(&[], 0), 0);
    assert_eq!(
        timeouts(&s.handle(status("s-r1", "src", StepState::Done), 200)),
        vec![t("seg_a", 100), t("seg_b", 800)]
    );
}

#[test]
fn it_is_never_zero() {
    let mut s = scheduler(Pipeline::new(P, 1000).step("a", &[]).step("b", &["a"]));
    s.handle(run(&[], 0), 0);
    let out = s.handle(status("s-r1", "a", StepState::Done), 1000);
    assert!(
        timeouts(&out).is_empty(),
        "no command at the deadline: {out:?}"
    );
    let out = {
        let mut s = scheduler(Pipeline::new(P, 1000).step("a", &[]).step("b", &["a"]));
        s.handle(run(&[], 0), 0);
        s.handle(status("s-r1", "a", StepState::Done), 999)
    };
    assert_eq!(timeouts(&out), vec![t("b", 1)]);
}
