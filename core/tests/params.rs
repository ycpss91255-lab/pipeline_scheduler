//! Request params (S3): forwarded unchanged in every Command; a key that no
//! step of the pipeline declares rejects the request, naming the key.
mod common;

use common::*;
use pipeline_scheduler_core::{Action, Mode, Pipeline, StepOpts, StepState};

/// a accepts "mode"; b accepts "level" and "mode"
fn p() -> Pipeline {
    Pipeline::new(P, 1000)
        .step_with("a", &[], StepOpts::new().accepts(&["mode"]))
        .step_with("b", &["a"], StepOpts::new().accepts(&["level", "mode"]))
}

fn commands(out: &[Action]) -> Vec<(String, Vec<(String, String)>)> {
    out.iter()
        .filter_map(|a| match a {
            Action::Command { step, params, .. } => Some((step.clone(), params.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn params_go_unchanged_into_every_command() {
    let mut s = scheduler(p());
    let given = [("level", "3"), ("mode", "fast")];
    let mut cmds = commands(&s.handle(run_on(P, &[], 0, &given), 0));
    cmds.extend(commands(&s.handle(status("r1", "a", StepState::Done), 10)));
    // every step gets all params, in the order given, even keys it does not declare
    assert_eq!(cmds, vec![("a".to_string(), kv(&given)), ("b".to_string(), kv(&given))]);
}

#[test]
fn no_params_means_empty_params() {
    let mut s = scheduler(p());
    let out = s.handle(run(&[], 0), 0);
    assert!(out.contains(&Action::Command {
        request_id: "r1".into(),
        step: "a".into(),
        mode: Mode::Once,
        params: vec![],
        timeout_ms: 1000,
    }));
}

#[test]
fn undeclared_key_is_rejected_naming_it() {
    let mut s = scheduler(p());
    let out = s.handle(run_on(P, &[], 0, &[("level", "3"), ("colour", "red")]), 0);
    let reasons = rejections(&out);
    assert_eq!(reasons.len(), 1, "{out:?}");
    assert!(reasons[0].contains("colour"), "reason names the key: {}", reasons[0]);
    assert_eq!(out.len(), 1, "no Accepted, Command or Log: {out:?}");
    assert_eq!(s.next_deadline(), None);
}

#[test]
fn pipeline_without_declared_keys_rejects_any_param() {
    let mut s = scheduler(chain_pipeline());
    let out = s.handle(run_on(P, &[], 0, &[("level", "3")]), 0);
    let reasons = rejections(&out);
    assert_eq!(reasons.len(), 1, "{out:?}");
    assert!(reasons[0].contains("level"), "{}", reasons[0]);
}
