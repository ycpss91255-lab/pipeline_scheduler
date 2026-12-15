use pipeline_scheduler_core::{Pipeline, PipelineError, Scheduler, StepOpts};

fn errors(p: Pipeline) -> Vec<PipelineError> {
    match Scheduler::new(vec![p], "s") {
        Ok(_) => panic!("invalid pipeline must not build a scheduler"),
        Err(e) => e,
    }
}

fn pl() -> Pipeline {
    Pipeline::new("vis", 1000)
}

#[test]
fn valid_pipelines_build() {
    assert!(Scheduler::new(vec![pl()], "s").is_ok());
    assert!(Scheduler::new(vec![pl().step("a", &[]).step("b", &["a"])], "s").is_ok());
    assert!(Scheduler::new(
        vec![pl().step("b", &["a"]).step("a", &[]).output("o", "b")],
        "s"
    )
    .is_ok());
    assert!(Scheduler::new(
        vec![pl()
            .step_with("a", &[], StepOpts::new().timeout_ms(50).accepts(&["level"]))
            .step("b", &["a"])],
        "s"
    )
    .is_ok());
}

#[test]
fn several_pipelines_build() {
    let a = Pipeline::new("set_a", 1000)
        .step("src", &[])
        .step("seg_a", &["src"]);
    let b = Pipeline::new("set_b", 500)
        .step("cam", &[])
        .step("seg_b", &["cam"]);
    assert!(Scheduler::new(vec![a, b], "s").is_ok());
}

#[test]
fn step_name_shared_across_pipelines_is_an_error() {
    let e = match Scheduler::new(
        vec![
            Pipeline::new("set_a", 1000)
                .step("src", &[])
                .step("seg_a", &["src"]),
            Pipeline::new("set_b", 500)
                .step("src", &[])
                .step("seg_b", &["src"]),
        ],
        "s",
    ) {
        Ok(_) => panic!("a step name used by two pipelines must not build"),
        Err(e) => e,
    };
    assert_eq!(
        e,
        vec![PipelineError::StepNameShared {
            step: "src".into(),
            pipelines: vec!["set_a".into(), "set_b".into()],
        }]
    );
    let msg = e[0].to_string();
    assert!(
        msg.contains("src") && msg.contains("set_a") && msg.contains("set_b"),
        "{msg}"
    );
}

#[test]
fn duplicate_pipeline_name() {
    let dup = || Pipeline::new("set_a", 1000).step("a", &[]);
    let e = match Scheduler::new(vec![dup(), dup()], "s") {
        Ok(_) => panic!("two pipelines named set_a must not build"),
        Err(e) => e,
    };
    assert_eq!(
        e,
        vec![PipelineError::DuplicatePipeline {
            pipeline: "set_a".into()
        }]
    );
    assert!(e[0].to_string().contains("set_a"));
}

#[test]
fn dependency_on_unknown_step() {
    let e = errors(pl().step("a", &[]).step("b", &["ghost"]));
    assert_eq!(
        e,
        vec![PipelineError::UnknownDependency {
            pipeline: "vis".into(),
            step: "b".into(),
            dependency: "ghost".into()
        }]
    );
    let msg = e[0].to_string();
    assert!(
        msg.contains('b') && msg.contains("ghost") && msg.contains("vis"),
        "{msg}"
    );
}

#[test]
fn output_from_unknown_step() {
    let e = errors(pl().step("a", &[]).output("2d", "ghost"));
    assert_eq!(
        e,
        vec![PipelineError::UnknownOutputStep {
            pipeline: "vis".into(),
            output: "2d".into(),
            step: "ghost".into()
        }]
    );
    let msg = e[0].to_string();
    assert!(
        msg.contains("2d") && msg.contains("ghost") && msg.contains("vis"),
        "{msg}"
    );
}

#[test]
fn duplicate_step_name() {
    let e = errors(pl().step("a", &[]).step("a", &[]));
    assert_eq!(
        e,
        vec![PipelineError::DuplicateStep {
            pipeline: "vis".into(),
            step: "a".into()
        }]
    );
    assert!(e[0].to_string().contains("vis"), "{}", e[0]);
}

#[test]
fn dependency_cycle() {
    let e = errors(
        pl().step("src", &[])
            .step("a", &["src", "c"])
            .step("b", &["a"])
            .step("c", &["b"]),
    );
    assert_eq!(e.len(), 1, "{e:?}");
    let PipelineError::Cycle { pipeline, steps } = &e[0] else {
        panic!("expected a cycle error, got {e:?}");
    };
    let mut steps = steps.clone();
    steps.sort();
    assert_eq!(
        steps,
        vec!["a", "b", "c"],
        "cycle names exactly the steps on it"
    );
    assert_eq!(pipeline, "vis");
    let msg = e[0].to_string();
    assert!(
        msg.contains('a') && msg.contains('b') && msg.contains('c') && msg.contains("vis"),
        "{msg}"
    );
}

#[test]
fn self_dependency_is_a_cycle() {
    let e = errors(pl().step("a", &["a"]));
    assert_eq!(
        e,
        vec![PipelineError::Cycle {
            pipeline: "vis".into(),
            steps: vec!["a".into()]
        }]
    );
}

#[test]
fn all_errors_reported_at_once() {
    let e = errors(
        pl().step("a", &[])
            .step("a", &[])
            .step("b", &["ghost"])
            .step("x", &["y"])
            .step("y", &["x"])
            .output("2d", "nowhere"),
    );
    assert!(
        e.contains(&PipelineError::DuplicateStep {
            pipeline: "vis".into(),
            step: "a".into()
        }),
        "{e:?}"
    );
    assert!(
        e.contains(&PipelineError::UnknownDependency {
            pipeline: "vis".into(),
            step: "b".into(),
            dependency: "ghost".into()
        }),
        "{e:?}"
    );
    assert!(
        e.contains(&PipelineError::UnknownOutputStep {
            pipeline: "vis".into(),
            output: "2d".into(),
            step: "nowhere".into()
        }),
        "{e:?}"
    );
    assert!(
        e.iter().any(|x| matches!(x, PipelineError::Cycle { .. })),
        "{e:?}"
    );
    assert_eq!(e.len(), 4, "{e:?}");
}

#[test]
fn zero_pipeline_timeout_is_an_error() {
    let e = match Scheduler::new(vec![Pipeline::new("vis", 0).step("a", &[])], "s") {
        Ok(_) => panic!("timeout_ms = 0 must not build"),
        Err(e) => e,
    };
    assert_eq!(
        e,
        vec![PipelineError::ZeroTimeout {
            pipeline: "vis".into()
        }]
    );
    assert!(e[0].to_string().contains("vis"), "{}", e[0]);
}

#[test]
fn zero_step_timeout_is_an_error() {
    let e = errors(
        pl().step("a", &[])
            .step_with("b", &["a"], StepOpts::new().timeout_ms(0)),
    );
    assert_eq!(
        e,
        vec![PipelineError::ZeroStepTimeout {
            pipeline: "vis".into(),
            step: "b".into()
        }]
    );
    let msg = e[0].to_string();
    assert!(msg.contains("vis") && msg.contains('b'), "{msg}");
}

#[test]
fn errors_from_several_pipelines_each_name_theirs() {
    let e = match Scheduler::new(
        vec![
            Pipeline::new("set_a", 1000).step("a", &["ghost"]),
            Pipeline::new("set_b", 1000).step("b", &["b"]),
        ],
        "s",
    ) {
        Ok(_) => panic!("invalid pipelines must not build"),
        Err(e) => e,
    };
    assert!(
        e.contains(&PipelineError::UnknownDependency {
            pipeline: "set_a".into(),
            step: "a".into(),
            dependency: "ghost".into()
        }),
        "{e:?}"
    );
    assert!(
        e.contains(&PipelineError::Cycle {
            pipeline: "set_b".into(),
            steps: vec!["b".into()]
        }),
        "{e:?}"
    );
    assert_eq!(e.len(), 2, "{e:?}");
}
