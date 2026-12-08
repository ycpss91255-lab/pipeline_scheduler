//! An invalid pipeline definition cannot build a Scheduler; every error is
//! reported at once and names the step(s) involved.
use pipeline_scheduler_core::{Pipeline, PipelineError, Scheduler};

fn errors(p: Pipeline) -> Vec<PipelineError> {
    match Scheduler::new(p) {
        Ok(_) => panic!("invalid pipeline must not build a scheduler"),
        Err(e) => e,
    }
}

#[test]
fn valid_pipelines_build() {
    assert!(Scheduler::new(Pipeline::new()).is_ok());
    assert!(Scheduler::new(Pipeline::new().step("a", &[]).step("b", &["a"])).is_ok());
    // declaration order does not matter
    assert!(Scheduler::new(Pipeline::new().step("b", &["a"]).step("a", &[]).output("o", "b")).is_ok());
}

#[test]
fn dependency_on_unknown_step() {
    let e = errors(Pipeline::new().step("a", &[]).step("b", &["ghost"]));
    assert_eq!(
        e,
        vec![PipelineError::UnknownDependency { step: "b".into(), dependency: "ghost".into() }]
    );
    let msg = e[0].to_string();
    assert!(msg.contains('b') && msg.contains("ghost"), "{msg}");
}

#[test]
fn output_from_unknown_step() {
    let e = errors(Pipeline::new().step("a", &[]).output("2d", "ghost"));
    assert_eq!(
        e,
        vec![PipelineError::UnknownOutputStep { output: "2d".into(), step: "ghost".into() }]
    );
    let msg = e[0].to_string();
    assert!(msg.contains("2d") && msg.contains("ghost"), "{msg}");
}

#[test]
fn duplicate_step_name() {
    let e = errors(Pipeline::new().step("a", &[]).step("a", &[]));
    assert_eq!(e, vec![PipelineError::DuplicateStep { step: "a".into() }]);
    assert!(e[0].to_string().contains('a'));
}

#[test]
fn dependency_cycle() {
    let e = errors(
        Pipeline::new()
            .step("src", &[])
            .step("a", &["src", "c"])
            .step("b", &["a"])
            .step("c", &["b"]),
    );
    assert_eq!(e.len(), 1, "{e:?}");
    let PipelineError::Cycle { steps } = &e[0] else {
        panic!("expected a cycle error, got {e:?}");
    };
    let mut steps = steps.clone();
    steps.sort();
    assert_eq!(steps, vec!["a", "b", "c"], "cycle names exactly the steps on it");
    let msg = e[0].to_string();
    assert!(msg.contains('a') && msg.contains('b') && msg.contains('c'), "{msg}");
}

#[test]
fn self_dependency_is_a_cycle() {
    let e = errors(Pipeline::new().step("a", &["a"]));
    assert_eq!(e, vec![PipelineError::Cycle { steps: vec!["a".into()] }]);
}

#[test]
fn all_errors_reported_at_once() {
    let e = errors(
        Pipeline::new()
            .step("a", &[])
            .step("a", &[])
            .step("b", &["ghost"])
            .step("x", &["y"])
            .step("y", &["x"])
            .output("2d", "nowhere"),
    );
    assert!(e.contains(&PipelineError::DuplicateStep { step: "a".into() }), "{e:?}");
    assert!(
        e.contains(&PipelineError::UnknownDependency { step: "b".into(), dependency: "ghost".into() }),
        "{e:?}"
    );
    assert!(
        e.contains(&PipelineError::UnknownOutputStep { output: "2d".into(), step: "nowhere".into() }),
        "{e:?}"
    );
    assert!(e.iter().any(|x| matches!(x, PipelineError::Cycle { .. })), "{e:?}");
    assert_eq!(e.len(), 4, "{e:?}");
}
