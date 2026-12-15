mod common;

use common::*;
use pipeline_scheduler_core::{Action, Outcome, Pipeline, StepOpts, StepState};

fn branched() -> Pipeline {
    Pipeline::new(P, DEFAULT_TIMEOUT)
        .select_by("target", "box")
        .step_with("src", &[], StepOpts::new().accepts(&["level"]))
        .step_with("seg_box", &["src"], StepOpts::new().branch("box"))
        .step_with("seg_point", &["src"], StepOpts::new().branch("point"))
        .step("post", &["seg_box", "seg_point"])
}

fn harness() -> Harness {
    Harness::new(branched())
        .script("src", Some(10))
        .script("seg_box", Some(10))
        .script("seg_point", Some(10))
        .script("post", Some(10))
}

fn run_with(params: &[(&str, &str)]) -> Harness {
    let mut h = harness();
    h.send(run_on(P, &[], 0, params));
    h.advance_to(1000);
    h
}

fn states_of(h: &Harness, step: &str) -> Vec<StepState> {
    h.log("s-r1")
        .iter()
        .filter(|r| r.step == step)
        .map(|r| r.state)
        .collect()
}

#[test]
fn steps_without_branch_always_run() {
    for target in ["box", "point"] {
        let h = run_with(&[("target", target)]);
        for step in ["src", "post"] {
            assert_eq!(
                h.command_count("s-r1", step),
                1,
                "{step} runs when target={target}"
            );
            assert!(
                states_of(&h, step).contains(&StepState::Done),
                "{step} done when target={target}"
            );
        }
        assert_eq!(
            h.finished("s-r1"),
            vec![Outcome::Completed],
            "target={target}"
        );
    }
}

#[test]
fn matching_branch_runs_and_other_branch_is_skipped() {
    let h = run_with(&[("target", "point")]);
    assert_eq!(h.commands("s-r1"), vec!["src", "seg_point", "post"]);
    assert_eq!(states_of(&h, "seg_box"), vec![StepState::Skipped]);
    assert!(states_of(&h, "seg_point").contains(&StepState::Done));
    assert_eq!(h.finished("s-r1"), vec![Outcome::Completed]);
}

#[test]
fn selecting_the_default_value_explicitly_runs_that_branch() {
    let h = run_with(&[("target", "box")]);
    assert_eq!(h.commands("s-r1"), vec!["src", "seg_box", "post"]);
    assert_eq!(states_of(&h, "seg_point"), vec![StepState::Skipped]);
    assert_eq!(h.finished("s-r1"), vec![Outcome::Completed]);
}

#[test]
fn missing_key_uses_default_branch() {
    let h = run_with(&[]);
    assert_eq!(h.commands("s-r1"), vec!["src", "seg_box", "post"]);
    assert_eq!(states_of(&h, "seg_point"), vec![StepState::Skipped]);
    assert!(states_of(&h, "seg_box").contains(&StepState::Done));
    assert_eq!(h.finished("s-r1"), vec![Outcome::Completed]);
}

#[test]
fn value_of_no_branch_fails_the_request() {
    let mut h = harness();
    let out = h.send(run_on(P, &[], 0, &[("target", "mask")]));
    let id = accepted_id(&out);
    assert_eq!(finished_in(&out, &id), vec![Outcome::Failed], "{out:?}");
    assert!(
        !out.iter().any(|a| matches!(a, Action::Command { .. })),
        "no step is commanded: {out:?}"
    );
    let logs = logs_in(&out);
    for step in ["src", "seg_box", "seg_point", "post"] {
        let states: Vec<_> = logs
            .iter()
            .filter(|r| r.step == step)
            .map(|r| r.state)
            .collect();
        assert_eq!(
            states,
            vec![StepState::Skipped],
            "{step} is skipped once: {out:?}"
        );
    }
    assert_eq!(logs.len(), 4, "only the four SKIPPED records: {out:?}");
    assert_eq!(h.sched.next_deadline(), None, "nothing in flight");
}

#[test]
fn select_by_key_is_accepted_without_any_step_declaring_it() {
    let mut h = harness();
    let out = h.send(run_on(P, &[], 0, &[("target", "point"), ("level", "3")]));
    assert!(rejections(&out).is_empty(), "{out:?}");
    accepted_id(&out);
}

#[test]
fn other_undeclared_keys_are_still_rejected() {
    let mut h = harness();
    let out = h.send(run_on(P, &[], 0, &[("target", "point"), ("colour", "red")]));
    let reasons = rejections(&out);
    assert_eq!(reasons.len(), 1, "{out:?}");
    assert!(reasons[0].contains("colour"), "{}", reasons[0]);
}

#[test]
fn branch_steps_receive_the_request_params_unchanged() {
    let mut h = harness();
    let given = [("target", "point"), ("level", "3")];
    h.send(run_on(P, &[], 0, &given));
    h.advance_to(1000);
    let params: Vec<_> = h
        .actions
        .iter()
        .filter_map(|(_, a)| match a {
            Action::Command { step, params, .. } => Some((step.clone(), params.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(
        params,
        ["src", "seg_point", "post"]
            .iter()
            .map(|s| (s.to_string(), kv(&given)))
            .collect::<Vec<_>>()
    );
}

#[test]
fn each_request_selects_its_own_branch() {
    let mut h = harness();
    h.send(run_on(P, &[], 0, &[("target", "point")]));
    h.send(run_on(P, &[], 0, &[]));
    h.advance_to(1000);
    assert_eq!(h.commands("s-r1"), vec!["src", "seg_point", "post"]);
    assert_eq!(h.commands("s-r2"), vec!["src", "seg_box", "post"]);
    assert_eq!(h.finished("s-r1"), vec![Outcome::Completed]);
    assert_eq!(h.finished("s-r2"), vec![Outcome::Completed]);
}
