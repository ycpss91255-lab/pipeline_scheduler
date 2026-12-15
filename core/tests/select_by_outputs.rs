mod common;

use common::*;
use pipeline_scheduler_core::{Action, Outcome, Pipeline, StepOpts};

fn branched() -> Pipeline {
    Pipeline::new(P, DEFAULT_TIMEOUT)
        .select_by("target", "box")
        .step("src", &[])
        .step_with("seg_box", &["src"], StepOpts::new().branch("box"))
        .step_with("seg_point", &["src"], StepOpts::new().branch("point"))
        .step("post", &["seg_box", "seg_point"])
        .output("raw", "src")
        .output("box_mask", "seg_box")
        .output("point_mask", "seg_point")
        .output("result", "post")
}

fn harness() -> Harness {
    Harness::new(branched())
        .script("src", Some(10))
        .script("seg_box", Some(10))
        .script("seg_point", Some(10))
        .script("post", Some(10))
}

fn assert_rejected_for(out: &[Action], output: &str, branch: &str) {
    let reasons = rejections(out);
    assert_eq!(reasons.len(), 1, "{out:?}");
    assert!(
        reasons[0].contains(output),
        "reason names the output '{output}': {}",
        reasons[0]
    );
    assert!(
        reasons[0].contains(branch),
        "reason names the selected branch '{branch}': {}",
        reasons[0]
    );
    assert_eq!(
        out.len(),
        1,
        "only the rejection, nothing accepted, logged or commanded: {out:?}"
    );
}

#[test]
fn output_of_unselected_branch_is_rejected() {
    let mut h = harness();
    let out = h.send(run_on(P, &["box_mask"], 0, &[("target", "point")]));
    assert_rejected_for(&out, "box_mask", "point");
}

#[test]
fn output_of_unselected_branch_is_rejected_when_default_branch_is_used() {
    let mut h = harness();
    let out = h.send(run_on(P, &["point_mask"], 0, &[]));
    assert_rejected_for(&out, "point_mask", "box");
}

#[test]
fn any_requested_output_outside_selected_branch_rejects_the_request() {
    let mut h = harness();
    let out = h.send(run_on(
        P,
        &["result", "box_mask"],
        0,
        &[("target", "point")],
    ));
    assert_rejected_for(&out, "box_mask", "point");
}

#[test]
fn rejected_request_leaves_nothing_in_flight() {
    let mut h = harness();
    h.send(run_on(P, &["box_mask"], 0, &[("target", "point")]));
    assert_eq!(h.sched.next_deadline(), None);
    assert!(h.advance_to(1000).is_empty());
}

#[test]
fn output_of_selected_branch_runs_as_usual() {
    let mut h = harness();
    let out = h.send(run_on(P, &["point_mask"], 0, &[("target", "point")]));
    assert!(rejections(&out).is_empty(), "{out:?}");
    accepted_id(&out);
    h.advance_to(1000);
    assert_eq!(h.commands("s-r1"), vec!["src", "seg_point"]);
    assert_eq!(h.finished("s-r1"), vec![Outcome::Completed]);
}

#[test]
fn output_of_default_branch_runs_as_usual_when_key_is_missing() {
    let mut h = harness();
    let out = h.send(run_on(P, &["box_mask"], 0, &[]));
    assert!(rejections(&out).is_empty(), "{out:?}");
    accepted_id(&out);
    h.advance_to(1000);
    assert_eq!(h.commands("s-r1"), vec!["src", "seg_box"]);
    assert_eq!(h.finished("s-r1"), vec![Outcome::Completed]);
}

#[test]
fn outputs_outside_any_branch_run_as_usual() {
    for params in [&[("target", "point")][..], &[][..]] {
        let mut h = harness();
        let out = h.send(run_on(P, &["raw", "result"], 0, params));
        assert!(rejections(&out).is_empty(), "params={params:?}: {out:?}");
        accepted_id(&out);
        h.advance_to(1000);
        assert_eq!(
            h.finished("s-r1"),
            vec![Outcome::Completed],
            "params={params:?}"
        );
    }
}
