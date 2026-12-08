//! Startup check: every config.toml is checked against the module specs
//! (`check_pipeline`), and step names must be unique across pipelines (a
//! StepCommand carries no pipeline name). Every error is returned, so the
//! node can refuse to start and list them all; warnings come separately.
//!
//! Topic names are also checked (`check_topics`) under `ns`, the namespace
//! of the scheduler node, which generated topic names start with.
//!
//! `check_startup(configs, modules, ns) -> StartupReport { errors, warnings }`;
//! `build_scheduler(configs, modules, ns)` returns the core `Scheduler` and
//! the warnings, or the report when there is any error.

use pipeline_scheduler_app::{build_scheduler, check_startup, StartupError, StartupReport, StartupWarning};
use pipeline_scheduler_contract::{Endpoint, ModuleSpec, PipelineConfig, Ref, WiringError, WiringWarning};
use pipeline_scheduler_core::{Action, Event, RunRequest};

const NS: &str = "vision";

fn modules() -> Vec<ModuleSpec> {
    [
        r#"
        [module]
        name = "src"
        [[outputs]]
        port = "out"
        type = "demo_msgs/msg/Frame"
        "#,
        r#"
        [module]
        name = "sink"
        [[inputs]]
        port = "in"
        type = "demo_msgs/msg/Frame"
        [[outputs]]
        port = "out"
        type = "demo_msgs/msg/Frame"
        "#,
    ]
    .iter()
    .map(|t| ModuleSpec::from_toml_str(t).expect("module.toml"))
    .collect()
}

/// A valid two-step pipeline `<name>`: `<a>` (src) -> `<b>` (sink), output from `<b>`.
fn chain(name: &str, a: &str, b: &str) -> PipelineConfig {
    PipelineConfig::from_toml_str(&format!(
        r#"
        [pipeline]
        name = "{name}"
        mode = "on_request"
        timeout_ms = 500

        [[step]]
        name = "{a}"
        module = "src"

        [[step]]
        name = "{b}"
        module = "sink"

        [[wire]]
        from = "{a}.out"
        to = "{b}.in"

        [[output]]
        name = "out"
        from = "{b}.out"
        "#
    ))
    .expect("config.toml")
}

/// `<name>`: step `<a>` (sink) whose input is not connected, plus an output
/// from an unknown step.
fn broken(name: &str, a: &str) -> PipelineConfig {
    PipelineConfig::from_toml_str(&format!(
        r#"
        [pipeline]
        name = "{name}"
        mode = "on_request"
        timeout_ms = 500

        [[step]]
        name = "{a}"
        module = "sink"

        [[output]]
        name = "out"
        from = "ghost.out"
        "#
    ))
    .expect("config.toml")
}

/// `<name>`: a valid chain plus step `<extra>` that no output needs (G14 warning).
fn with_unused(name: &str, extra: &str) -> PipelineConfig {
    let mut config = chain(name, &format!("{name}_a"), &format!("{name}_b"));
    let unused = PipelineConfig::from_toml_str(&format!(
        r#"
        [pipeline]
        name = "x"
        mode = "on_request"
        timeout_ms = 1
        [[step]]
        name = "{extra}"
        module = "src"
        "#
    ))
    .expect("config.toml");
    config.steps.extend(unused.steps);
    config
}

#[test]
fn valid_configs_give_an_empty_report() {
    let report = check_startup(&[chain("p1", "a1", "b1"), chain("p2", "a2", "b2")], &modules(), NS);
    assert_eq!(report, StartupReport::default());
    assert!(report.is_ok());
}

#[test]
fn wiring_errors_are_reported_with_their_pipeline() {
    let report = check_startup(&[chain("good", "a", "b"), broken("bad", "x")], &modules(), NS);
    assert!(!report.is_ok());
    assert_eq!(
        report.errors,
        vec![
            StartupError::Wiring {
                pipeline: "bad".into(),
                error: WiringError::UnknownStep { step: "ghost".into(), at: Ref::Output { name: "out".into() } },
            },
            StartupError::Wiring {
                pipeline: "bad".into(),
                error: WiringError::UnconnectedInput { step: "x".into(), port: "in".into() },
            },
        ]
    );
}

#[test]
fn step_name_used_by_two_pipelines_is_an_error() {
    let report = check_startup(&[chain("p1", "cam", "b1"), chain("p2", "cam", "b2")], &modules(), NS);
    assert_eq!(
        report.errors,
        vec![StartupError::StepNameShared { step: "cam".into(), pipelines: vec!["p1".into(), "p2".into()] }]
    );
}

#[test]
fn pipeline_name_used_twice_is_an_error() {
    let report = check_startup(&[chain("p", "a1", "b1"), chain("p", "a2", "b2")], &modules(), NS);
    assert_eq!(report.errors, vec![StartupError::DuplicatePipeline { pipeline: "p".into() }]);
}

#[test]
fn every_error_of_every_pipeline_is_reported() {
    let report = check_startup(
        &[broken("bad1", "x1"), chain("p1", "cam", "b1"), broken("bad2", "x2"), chain("p2", "cam", "b2")],
        &modules(),
        NS,
    );
    let wiring_pipelines: Vec<&str> = report
        .errors
        .iter()
        .filter_map(|e| match e {
            StartupError::Wiring { pipeline, .. } => Some(pipeline.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(wiring_pipelines, vec!["bad1", "bad1", "bad2", "bad2"]);
    assert!(report
        .errors
        .contains(&StartupError::StepNameShared { step: "cam".into(), pipelines: vec!["p1".into(), "p2".into()] }));
}

#[test]
fn warnings_come_separately_and_are_not_errors() {
    let report = check_startup(&[with_unused("p", "idle")], &modules(), NS);
    assert!(report.errors.is_empty());
    assert!(report.is_ok());
    assert_eq!(
        report.warnings,
        vec![StartupWarning { pipeline: "p".into(), warning: WiringWarning::UnusedStep { step: "idle".into() } }]
    );
}

#[test]
fn warnings_are_kept_when_there_are_errors() {
    let report = check_startup(&[with_unused("p", "idle"), broken("bad", "x")], &modules(), NS);
    assert!(!report.errors.is_empty());
    assert!(report
        .warnings
        .contains(&StartupWarning { pipeline: "p".into(), warning: WiringWarning::UnusedStep { step: "idle".into() } }));
}

#[test]
fn errors_display_their_pipeline() {
    let report = check_startup(&[broken("bad", "x")], &modules(), NS);
    let text = report.errors[0].to_string();
    assert!(text.contains("bad") && text.contains("ghost"), "{text}");
}

#[test]
fn build_scheduler_refuses_to_start_with_errors() {
    let Err(report) = build_scheduler(&[chain("p1", "cam", "b1"), chain("p2", "cam", "b2")], &modules(), NS) else {
        panic!("must refuse to start");
    };
    assert_eq!(report.errors.len(), 1);
}

#[test]
fn build_scheduler_runs_valid_configs_and_returns_warnings() {
    let (mut scheduler, warnings) =
        build_scheduler(&[chain("p1", "a1", "b1"), with_unused("p2", "idle")], &modules(), NS).expect("valid");
    assert_eq!(warnings.len(), 1);
    let out = scheduler.handle(
        Event::Run(RunRequest { pipeline: "p1".into(), outputs: vec![], deadline_ms: 0, params: vec![] }),
        0,
    );
    assert_eq!(out[0], Action::Accepted { request_id: "r1".into() });
}

/// `chain(name, "a", "b")` whose wire publishes on `topic`.
fn chain_on_topic(name: &str, topic: &str) -> PipelineConfig {
    let mut config = chain(name, "a", "b");
    config.wires[0].topic = Some(topic.into());
    config
}

fn ep(step: &str, port: &str) -> Endpoint {
    Endpoint { step: step.into(), port: port.into() }
}

#[test]
fn topic_collisions_are_errors() {
    // a.out is overridden onto the generated topic of the output port b.out
    let report = check_startup(&[chain_on_topic("p", "/vision/p/b/out")], &modules(), NS);
    assert_eq!(
        report.errors,
        vec![StartupError::Wiring {
            pipeline: "p".into(),
            error: WiringError::TopicCollision {
                topic: "/vision/p/b/out".into(),
                first: ep("a", "out"),
                second: ep("b", "out"),
            },
        }]
    );
}

#[test]
fn topics_are_checked_under_the_given_namespace() {
    // under another namespace b.out is /other/p/b/out: no collision
    let report = check_startup(&[chain_on_topic("p", "/vision/p/b/out")], &modules(), "other");
    assert!(report.is_ok(), "{report:?}");
}

#[test]
fn build_scheduler_refuses_topic_collisions() {
    assert!(build_scheduler(&[chain_on_topic("p", "/vision/p/b/out")], &modules(), NS).is_err());
}

// ---- topics across pipelines ----
//
// An output topic of one pipeline must not be an output topic of another:
// `StartupError::SharedTopic { topic, first, second }`, each side a
// `PipelinePort { pipeline, port }`; `first` is the earlier pipeline in the
// given order. One error per topic and pipeline pair.

use pipeline_scheduler_app::PipelinePort;

/// `chain(name, <name>_a, <name>_b)` whose wire publishes on `topic`.
fn named_chain_on_topic(name: &str, topic: &str) -> PipelineConfig {
    let mut config = chain(name, &format!("{name}_a"), &format!("{name}_b"));
    config.wires[0].topic = Some(topic.into());
    config
}

fn port(pipeline: &str, step: &str, name: &str) -> PipelinePort {
    PipelinePort { pipeline: pipeline.into(), port: ep(step, name) }
}

#[test]
fn output_topic_shared_by_two_pipelines_is_an_error() {
    let report = check_startup(
        &[named_chain_on_topic("p1", "/shared"), named_chain_on_topic("p2", "/shared")],
        &modules(),
        NS,
    );
    assert_eq!(
        report.errors,
        vec![StartupError::SharedTopic {
            topic: "/shared".into(),
            first: port("p1", "p1_a", "out"),
            second: port("p2", "p2_a", "out"),
        }]
    );
}

#[test]
fn generated_topic_of_another_pipeline_counts() {
    // p2's wire is overridden onto p1's generated topic for p1_b.out
    let report = check_startup(
        &[chain("p1", "p1_a", "p1_b"), named_chain_on_topic("p2", "/vision/p1/p1_b/out")],
        &modules(),
        NS,
    );
    assert_eq!(
        report.errors,
        vec![StartupError::SharedTopic {
            topic: "/vision/p1/p1_b/out".into(),
            first: port("p1", "p1_b", "out"),
            second: port("p2", "p2_a", "out"),
        }]
    );
}

#[test]
fn three_pipelines_on_one_topic_give_one_error_per_later_pipeline() {
    let report = check_startup(
        &[
            named_chain_on_topic("p1", "/shared"),
            named_chain_on_topic("p2", "/shared"),
            named_chain_on_topic("p3", "/shared"),
        ],
        &modules(),
        NS,
    );
    let pairs: Vec<(String, String)> = report
        .errors
        .iter()
        .filter_map(|e| match e {
            StartupError::SharedTopic { first, second, .. } => Some((first.pipeline.clone(), second.pipeline.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(pairs, vec![("p1".into(), "p2".into()), ("p1".into(), "p3".into())]);
}

#[test]
fn shared_topic_error_names_both_pipelines_and_the_topic() {
    let report = check_startup(
        &[named_chain_on_topic("p1", "/shared"), named_chain_on_topic("p2", "/shared")],
        &modules(),
        NS,
    );
    let text = report.errors[0].to_string();
    assert!(text.contains("/shared") && text.contains("p1") && text.contains("p2"), "{text}");
}

#[test]
fn build_scheduler_refuses_a_topic_shared_by_pipelines() {
    let configs = [named_chain_on_topic("p1", "/shared"), named_chain_on_topic("p2", "/shared")];
    assert!(build_scheduler(&configs, &modules(), NS).is_err());
}
