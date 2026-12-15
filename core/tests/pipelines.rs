mod common;

use common::*;
use pipeline_scheduler_core::{Action, Mode, Outcome, Pipeline, Scheduler, StepState};

fn two() -> Scheduler {
    Scheduler::new(
        vec![
            Pipeline::new("set_a", 300)
                .step("src", &[])
                .step("seg", &["src"]),
            Pipeline::new("set_b", 100).step("cam", &[]),
        ],
        "s",
    )
    .expect("valid pipelines")
}

fn cmd(id: &str, step: &str, timeout_ms: u64) -> Action {
    Action::Command {
        request_id: id.into(),
        step: step.into(),
        mode: Mode::Once,
        params: vec![],
        timeout_ms,
        skipped_inputs: vec![],
    }
}

#[test]
fn run_selects_the_named_pipeline() {
    let mut s = two();
    let out = s.handle(run_on("set_b", &[], 0, &[]), 0);
    assert_eq!(
        out,
        vec![
            Action::Accepted {
                request_id: "s-r1".into()
            },
            cmd("s-r1", "cam", 100)
        ]
    );
    let out = s.handle(run_on("set_a", &[], 0, &[]), 0);
    assert_eq!(
        out,
        vec![
            Action::Accepted {
                request_id: "s-r2".into()
            },
            cmd("s-r2", "src", 300)
        ]
    );
}

#[test]
fn requests_on_different_pipelines_progress_independently() {
    let mut s = two();
    s.handle(run_on("set_a", &[], 0, &[]), 0);
    s.handle(run_on("set_b", &[], 0, &[]), 0);
    let out = s.handle(status("s-r2", "cam", StepState::Done), 10);
    assert_eq!(finished_in(&out, "s-r2"), vec![Outcome::Completed]);
    let out = s.handle(status("s-r1", "src", StepState::Done), 20);
    assert!(out.contains(&cmd("s-r1", "seg", 280)), "{out:?}");
    assert!(s
        .handle(status("s-r1", "cam", StepState::Done), 30)
        .is_empty());
}

#[test]
fn zero_deadline_uses_the_selected_pipelines_timeout() {
    let mut s = two();
    s.handle(run_on("set_a", &[], 0, &[]), 0);
    assert_eq!(s.next_deadline(), Some(300));
    s.handle(run_on("set_b", &[], 0, &[]), 50);
    assert_eq!(s.next_deadline(), Some(150));
}

#[test]
fn unknown_pipeline_is_rejected_naming_it() {
    let mut s = two();
    let out = s.handle(run_on("set_c", &[], 0, &[]), 0);
    let reasons = rejections(&out);
    assert_eq!(reasons.len(), 1, "{out:?}");
    assert!(
        reasons[0].contains("set_c"),
        "reason names the pipeline: {}",
        reasons[0]
    );
    assert_eq!(out.len(), 1, "nothing else: {out:?}");
    assert_eq!(s.next_deadline(), None);
}

#[test]
fn outputs_are_looked_up_in_the_selected_pipeline() {
    let mut s = Scheduler::new(
        vec![
            Pipeline::new("set_a", 300)
                .step("src", &[])
                .output("2d", "src"),
            Pipeline::new("set_b", 300)
                .step("cam", &[])
                .output("3d", "cam"),
        ],
        "s",
    )
    .expect("valid pipelines");
    let out = s.handle(run_on("set_a", &["3d"], 0, &[]), 0);
    let reasons = rejections(&out);
    assert_eq!(reasons.len(), 1, "3d belongs to set_b: {out:?}");
    assert!(reasons[0].contains("3d"), "{}", reasons[0]);
}
