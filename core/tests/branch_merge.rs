mod common;

use common::*;
use pipeline_scheduler_core::{Action, Outcome, Pipeline, StepOpts, StepState};

fn merged() -> Pipeline {
    Pipeline::new(P, DEFAULT_TIMEOUT)
        .select_by("target", "box")
        .step("src", &[])
        .step_with(
            "seg_box",
            &["src"],
            StepOpts::new().branch("box").input("image", "src"),
        )
        .step_with(
            "seg_point",
            &["src"],
            StepOpts::new().branch("point").input("image", "src"),
        )
        .step_with(
            "cmp",
            &["seg_box", "seg_point"],
            StepOpts::new()
                .input("box_mask", "seg_box")
                .input("point_mask", "seg_point"),
        )
        .step_with(
            "draw",
            &["seg_point"],
            StepOpts::new().input("mask", "seg_point"),
        )
        .step_with("show", &["draw"], StepOpts::new().input("overlay", "draw"))
        .step_with(
            "annotate",
            &["src", "draw"],
            StepOpts::new()
                .input("frame", "src")
                .input("overlay", "draw"),
        )
        .output("result", "cmp")
        .output("drawn", "draw")
        .output("shown", "show")
        .output("annotated", "annotate")
}

fn run_merged(params: &[(&str, &str)]) -> Harness {
    run_pipeline(merged(), params)
}

fn run_pipeline(pipeline: Pipeline, params: &[(&str, &str)]) -> Harness {
    let mut h = Harness::new(pipeline);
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

fn skipped_inputs_of(h: &Harness, step: &str) -> Vec<Vec<String>> {
    h.actions
        .iter()
        .filter_map(|(_, a)| match a {
            Action::Command {
                request_id,
                step: s,
                skipped_inputs,
                ..
            } if request_id == "s-r1" && s == step => Some(skipped_inputs.clone()),
            _ => None,
        })
        .collect()
}

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn merge_step_whose_deps_are_all_skipped_is_skipped() {
    let h = run_merged(&[("target", "box")]);
    assert_eq!(h.command_count("s-r1", "draw"), 0, "{:?}", h.actions);
    assert_eq!(states_of(&h, "draw"), vec![StepState::Skipped]);
    assert_eq!(h.finished("s-r1"), vec![Outcome::Completed]);
}

#[test]
fn skipped_merge_step_skips_steps_that_depend_only_on_it() {
    let h = run_merged(&[("target", "box")]);
    assert_eq!(h.command_count("s-r1", "show"), 0, "{:?}", h.actions);
    assert_eq!(states_of(&h, "show"), vec![StepState::Skipped]);
}

#[test]
fn merge_step_with_one_executed_dep_is_commanded_with_the_skipped_port() {
    let h = run_merged(&[("target", "box")]);
    assert_eq!(skipped_inputs_of(&h, "cmp"), vec![strings(&["point_mask"])]);
    assert!(states_of(&h, "cmp").contains(&StepState::Done));

    let h = run_merged(&[("target", "point")]);
    assert_eq!(skipped_inputs_of(&h, "cmp"), vec![strings(&["box_mask"])]);
    assert!(states_of(&h, "cmp").contains(&StepState::Done));
}

#[test]
fn port_from_a_step_skipped_by_propagation_is_listed() {
    let h = run_merged(&[("target", "box")]);
    assert_eq!(
        skipped_inputs_of(&h, "annotate"),
        vec![strings(&["overlay"])]
    );
    assert!(states_of(&h, "annotate").contains(&StepState::Done));
}

#[test]
fn every_port_wired_from_a_skipped_step_is_listed_in_declaration_order() {
    let pipeline = Pipeline::new(P, DEFAULT_TIMEOUT)
        .select_by("target", "box")
        .step("src", &[])
        .step_with("seg_box", &["src"], StepOpts::new().branch("box"))
        .step_with("seg_point", &["src"], StepOpts::new().branch("point"))
        .step_with(
            "cmp",
            &["seg_box", "seg_point"],
            StepOpts::new()
                .input("point_mask", "seg_point")
                .input("box_mask", "seg_box")
                .input("point_score", "seg_point"),
        );
    let h = run_pipeline(pipeline, &[("target", "box")]);
    assert_eq!(
        skipped_inputs_of(&h, "cmp"),
        vec![strings(&["point_mask", "point_score"])]
    );
}

#[test]
fn after_edge_to_a_skipped_step_carries_no_port() {
    let pipeline = Pipeline::new(P, DEFAULT_TIMEOUT)
        .select_by("target", "box")
        .step("src", &[])
        .step_with("seg_box", &["src"], StepOpts::new().branch("box"))
        .step_with("seg_point", &["src"], StepOpts::new().branch("point"))
        .step_with(
            "post",
            &["seg_box", "seg_point"],
            StepOpts::new().input("mask", "seg_box"),
        );

    let h = run_pipeline(pipeline.clone(), &[("target", "box")]);
    assert_eq!(skipped_inputs_of(&h, "post"), vec![Vec::<String>::new()]);

    let h = run_pipeline(pipeline, &[("target", "point")]);
    assert_eq!(skipped_inputs_of(&h, "post"), vec![strings(&["mask"])]);
}

#[test]
fn step_whose_after_deps_are_all_skipped_is_skipped() {
    let pipeline = Pipeline::new(P, DEFAULT_TIMEOUT)
        .select_by("target", "box")
        .step("src", &[])
        .step_with("seg_box", &["src"], StepOpts::new().branch("box"))
        .step_with("seg_point", &["src"], StepOpts::new().branch("point"))
        .step("notify", &["seg_point"]);
    let h = run_pipeline(pipeline, &[("target", "box")]);
    assert_eq!(h.command_count("s-r1", "notify"), 0, "{:?}", h.actions);
    assert_eq!(states_of(&h, "notify"), vec![StepState::Skipped]);
    assert_eq!(h.finished("s-r1"), vec![Outcome::Completed]);
}

#[test]
fn steps_with_no_skipped_upstream_get_empty_skipped_inputs() {
    let h = run_merged(&[("target", "box")]);
    for step in ["src", "seg_box"] {
        assert_eq!(
            skipped_inputs_of(&h, step),
            vec![Vec::<String>::new()],
            "{step}"
        );
    }
}

#[test]
fn pipeline_without_branches_sends_empty_skipped_inputs() {
    let pipeline = Pipeline::new(P, DEFAULT_TIMEOUT)
        .step("src", &[])
        .step_with("seg_a", &["src"], StepOpts::new().input("image", "src"))
        .step_with("seg_b", &["src"], StepOpts::new().input("image", "src"))
        .step_with(
            "cmp",
            &["seg_a", "seg_b"],
            StepOpts::new().input("a", "seg_a").input("b", "seg_b"),
        );
    let h = run_pipeline(pipeline, &[]);
    assert_eq!(h.commands("s-r1"), vec!["src", "seg_a", "seg_b", "cmp"]);
    for step in ["src", "seg_a", "seg_b", "cmp"] {
        assert_eq!(
            skipped_inputs_of(&h, step),
            vec![Vec::<String>::new()],
            "{step}"
        );
    }
    assert_eq!(h.finished("s-r1"), vec![Outcome::Completed]);
}

#[test]
fn run_rejects_output_of_merge_step_that_is_always_skipped() {
    for params in [&[("target", "box")][..], &[][..]] {
        let mut h = Harness::new(merged());
        let out = h.send(run_on(P, &["drawn"], 0, params));
        let reasons = rejections(&out);
        assert_eq!(reasons.len(), 1, "params={params:?}: {out:?}");
        assert!(reasons[0].contains("drawn"), "{}", reasons[0]);
        assert!(
            !out.iter()
                .any(|a| matches!(a, Action::Accepted { .. } | Action::Command { .. })),
            "{out:?}"
        );
        assert_eq!(h.sched.next_deadline(), None, "nothing in flight");
    }
}

#[test]
fn run_rejects_output_of_step_skipped_by_propagation() {
    let mut h = Harness::new(merged());
    let out = h.send(run_on(P, &["shown"], 0, &[("target", "box")]));
    let reasons = rejections(&out);
    assert_eq!(reasons.len(), 1, "{out:?}");
    assert!(reasons[0].contains("shown"), "{}", reasons[0]);
}

#[test]
fn run_rejects_when_any_requested_output_is_always_skipped() {
    let mut h = Harness::new(merged());
    let out = h.send(run_on(P, &["result", "drawn"], 0, &[("target", "box")]));
    let reasons = rejections(&out);
    assert_eq!(reasons.len(), 1, "{out:?}");
    assert!(reasons[0].contains("drawn"), "{}", reasons[0]);
}

#[test]
fn run_accepts_output_of_merge_step_with_an_executed_dep() {
    let mut h = Harness::new(merged());
    let out = h.send(run_on(P, &["result", "annotated"], 0, &[("target", "box")]));
    assert!(rejections(&out).is_empty(), "{out:?}");
    accepted_id(&out);
    h.advance_to(1000);
    assert_eq!(h.finished("s-r1"), vec![Outcome::Completed]);
}

#[test]
fn run_accepts_output_of_merge_step_when_its_branch_is_selected() {
    let mut h = Harness::new(merged());
    let out = h.send(run_on(P, &["shown"], 0, &[("target", "point")]));
    assert!(rejections(&out).is_empty(), "{out:?}");
    accepted_id(&out);
    h.advance_to(1000);
    assert_eq!(h.commands("s-r1"), vec!["src", "seg_point", "draw", "show"]);
    assert_eq!(h.finished("s-r1"), vec![Outcome::Completed]);
}
