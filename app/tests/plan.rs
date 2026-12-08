//! config.toml + module.toml -> core pipeline.
//!
//! `PipelinePlan::from_config(config, modules)` is a plain, inspectable view
//! of what the core gets; `PipelinePlan::to_pipeline()` builds the core
//! `Pipeline` from it.
//!
//! - name and `timeout_ms` come from `[pipeline]`; per-step `timeout_ms`
//!   from `[[step]]`.
//! - A step's dependencies are the upstream steps of the wires into it (wire
//!   order), then its `after` list; each step once (first occurrence kept).
//!   An external `[[input]]` adds no dependency.
//! - Outputs map each `[[output]]` name to the step of its `from` (config order).
//! - A step accepts the request param keys its module declares under
//!   `[request_params]`.

use pipeline_scheduler_app::{PipelinePlan, StepPlan};
use pipeline_scheduler_contract::{ModuleSpec, PipelineConfig};
use pipeline_scheduler_core::{Action, Event, Mode, Outcome, RunRequest, Scheduler, StepState, StepStatus};

fn modules() -> Vec<ModuleSpec> {
    [
        r#"
        [module]
        name = "camera"
        [[outputs]]
        port = "frame"
        type = "demo_msgs/msg/Frame"
        "#,
        r#"
        [module]
        name = "seg"
        [request_params]
        keys = ["seg_threshold"]
        [[inputs]]
        port = "image"
        type = "demo_msgs/msg/Frame"
        [[inputs]]
        port = "prompt"
        type = "demo_msgs/msg/Prompt"
        [[outputs]]
        port = "mask"
        type = "demo_msgs/msg/Mask"
        "#,
        r#"
        [module]
        name = "cmp"
        [request_params]
        keys = ["storage_level", "cmp_mode"]
        [[inputs]]
        port = "a"
        type = "demo_msgs/msg/Mask"
        [[inputs]]
        port = "b"
        type = "demo_msgs/msg/Mask"
        [[outputs]]
        port = "result"
        type = "demo_msgs/msg/Mask"
        "#,
    ]
    .iter()
    .map(|t| ModuleSpec::from_toml_str(t).expect("module.toml"))
    .collect()
}

/// camera -> seg_a, seg_b (prompts are external inputs) -> cmp.
/// `cmp` also lists `seg_a` in `after` (a duplicate of a wire) and `camera`.
const CONFIG: &str = r#"
[pipeline]
name = "vis"
mode = "on_request"
timeout_ms = 3000

[[step]]
name = "camera"
module = "camera"

[[step]]
name = "seg_a"
module = "seg"
timeout_ms = 800

[[step]]
name = "seg_b"
module = "seg"

[[step]]
name = "cmp"
module = "cmp"
after = ["seg_a", "camera"]

[[input]]
name = "prompt_a"
topic = "/prompts/a"
type = "demo_msgs/msg/Prompt"
to = "seg_a.prompt"

[[input]]
name = "prompt_b"
topic = "/prompts/b"
type = "demo_msgs/msg/Prompt"
to = "seg_b.prompt"

[[wire]]
from = "camera.frame"
to = "seg_a.image"

[[wire]]
from = "camera.frame"
to = "seg_b.image"

[[wire]]
from = "seg_b.mask"
to = "cmp.b"

[[wire]]
from = "seg_a.mask"
to = "cmp.a"

[[output]]
name = "result"
from = "cmp.result"

[[output]]
name = "mask_a"
from = "seg_a.mask"
"#;

fn plan() -> PipelinePlan {
    let config = PipelineConfig::from_toml_str(CONFIG).expect("config.toml");
    PipelinePlan::from_config(&config, &modules())
}

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn step<'a>(plan: &'a PipelinePlan, name: &str) -> &'a StepPlan {
    plan.steps.iter().find(|s| s.name == name).unwrap_or_else(|| panic!("no step {name}"))
}

#[test]
fn plan_takes_name_and_pipeline_timeout() {
    let p = plan();
    assert_eq!(p.name, "vis");
    assert_eq!(p.timeout_ms, 3000);
}

#[test]
fn plan_keeps_steps_in_config_order() {
    let names: Vec<_> = plan().steps.iter().map(|s| s.name.clone()).collect();
    assert_eq!(names, strings(&["camera", "seg_a", "seg_b", "cmp"]));
}

#[test]
fn plan_takes_per_step_timeout() {
    let p = plan();
    assert_eq!(step(&p, "seg_a").timeout_ms, Some(800));
    assert_eq!(step(&p, "seg_b").timeout_ms, None);
}

#[test]
fn external_input_adds_no_dependency() {
    let p = plan();
    assert!(step(&p, "camera").deps.is_empty());
    // seg_a is fed by camera (wire) and prompt_a (external input): only camera
    assert_eq!(step(&p, "seg_a").deps, strings(&["camera"]));
    assert_eq!(step(&p, "seg_b").deps, strings(&["camera"]));
}

#[test]
fn deps_are_wire_upstreams_then_after_without_duplicates() {
    // wires into cmp: seg_b, seg_a (wire order); after: seg_a (dup), camera
    assert_eq!(step(&plan(), "cmp").deps, strings(&["seg_b", "seg_a", "camera"]));
}

#[test]
fn several_wires_from_one_upstream_give_one_dependency() {
    let config = PipelineConfig::from_toml_str(
        r#"
        [pipeline]
        name = "p"
        mode = "on_request"
        timeout_ms = 100

        [[step]]
        name = "src"
        module = "seg"

        [[step]]
        name = "join"
        module = "cmp"

        [[input]]
        name = "img"
        topic = "/img"
        type = "demo_msgs/msg/Frame"
        to = "src.image"

        [[input]]
        name = "pr"
        topic = "/pr"
        type = "demo_msgs/msg/Prompt"
        to = "src.prompt"

        [[wire]]
        from = "src.mask"
        to = "join.a"

        [[wire]]
        from = "src.mask"
        to = "join.b"

        [[output]]
        name = "out"
        from = "join.result"
        "#,
    )
    .expect("config.toml");
    let p = PipelinePlan::from_config(&config, &modules());
    assert_eq!(step(&p, "join").deps, strings(&["src"]));
}

#[test]
fn outputs_map_to_their_steps_in_config_order() {
    assert_eq!(
        plan().outputs,
        vec![("result".to_string(), "cmp".to_string()), ("mask_a".to_string(), "seg_a".to_string())]
    );
}

#[test]
fn step_accepts_its_module_request_params() {
    let p = plan();
    assert!(step(&p, "camera").accepts.is_empty());
    assert_eq!(step(&p, "seg_a").accepts, strings(&["seg_threshold"]));
    assert_eq!(step(&p, "cmp").accepts, strings(&["storage_level", "cmp_mode"]));
}

// ---- the plan drives the core as configured ----

fn scheduler() -> Scheduler {
    Scheduler::new(vec![plan().to_pipeline()]).expect("valid pipeline")
}

fn run(outputs: &[&str], params: &[(&str, &str)]) -> Event {
    Event::Run(RunRequest {
        pipeline: "vis".into(),
        outputs: strings(outputs),
        deadline_ms: 0,
        params: params.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
    })
}

fn done(step: &str) -> Event {
    Event::Status(StepStatus {
        request_id: "r1".into(),
        step: step.into(),
        state: StepState::Done,
        detail: String::new(),
    })
}

fn commanded(actions: &[Action]) -> Vec<String> {
    actions
        .iter()
        .filter_map(|a| match a {
            Action::Command { step, .. } => Some(step.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn core_pipeline_follows_the_config_dependencies() {
    let mut s = scheduler();
    assert_eq!(commanded(&s.handle(run(&[], &[]), 0)), strings(&["camera"]));
    let mut after_camera = commanded(&s.handle(done("camera"), 1));
    after_camera.sort();
    assert_eq!(after_camera, strings(&["seg_a", "seg_b"]));
    assert!(commanded(&s.handle(done("seg_a"), 2)).is_empty());
    assert_eq!(commanded(&s.handle(done("seg_b"), 3)), strings(&["cmp"]));
    let out = s.handle(done("cmp"), 4);
    assert!(out.contains(&Action::Finished { request_id: "r1".into(), outcome: Outcome::Completed }));
}

#[test]
fn core_pipeline_uses_the_pipeline_timeout() {
    let mut s = scheduler();
    s.handle(run(&[], &[]), 0);
    assert_eq!(s.next_deadline(), Some(3000));
}

#[test]
fn core_pipeline_uses_the_step_timeout() {
    let mut s = scheduler();
    s.handle(run(&[], &[]), 0);
    s.handle(done("camera"), 100); // seg_a commanded at 100, limit 800
    assert_eq!(s.next_deadline(), Some(900));
}

#[test]
fn core_pipeline_knows_the_outputs() {
    let mut s = scheduler();
    let out = s.handle(run(&["mask_a"], &[]), 0);
    assert_eq!(out[0], Action::Accepted { request_id: "r1".into() });
    for skipped in ["seg_b", "cmp"] {
        assert!(
            out.iter().any(|a| matches!(a, Action::Log(r) if r.step == skipped && r.state == StepState::Skipped)),
            "{skipped} should be SKIPPED: {out:?}"
        );
    }
}

#[test]
fn core_pipeline_accepts_declared_request_params_only() {
    let mut s = scheduler();
    let out = s.handle(run(&[], &[("storage_level", "2")]), 0);
    assert_eq!(out[0], Action::Accepted { request_id: "r1".into() });
    assert!(out.contains(&Action::Command {
        request_id: "r1".into(),
        step: "camera".into(),
        mode: Mode::Once,
        params: vec![("storage_level".into(), "2".into())],
        timeout_ms: 3000,
    }));

    let out = s.handle(run(&[], &[("not_declared", "1")]), 1);
    assert!(matches!(&out[..], [Action::Rejected { reason }] if reason.contains("not_declared")), "{out:?}");
}
