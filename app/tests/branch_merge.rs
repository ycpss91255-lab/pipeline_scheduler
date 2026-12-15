use pipeline_scheduler_app::{step_command, PipelinePlan, StepPlan};
use pipeline_scheduler_contract::{ModuleSpec, PipelineConfig};
use pipeline_scheduler_core::{Action, Event, Mode, RunRequest, Scheduler, StepState, StepStatus};

const CONFIG: &str = r#"
[pipeline]
name = "vis"
mode = "on_request"
timeout_ms = 3000
select_by = "target"
default_branch = "box"

[[step]]
name = "src"
module = "camera"

[[step]]
name = "seg_box"
module = "seg"
branch = "box"

[[step]]
name = "seg_point"
module = "seg"
branch = "point"

[[step]]
name = "cmp"
module = "cmp"
after = ["src"]

[[input]]
name = "prompt"
topic = "/prompt"
type = "demo_msgs/msg/Prompt"
to = "seg_box.prompt"

[[wire]]
from = "src.frame"
to = "seg_box.image"

[[wire]]
from = "src.frame"
to = "seg_point.image"

[[wire]]
from = "seg_point.mask"
to = "cmp.b"

[[wire]]
from = "seg_box.mask"
to = "cmp.a"

[[output]]
name = "result"
from = "cmp.result"
"#;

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

fn plan() -> PipelinePlan {
    let config = PipelineConfig::from_toml_str(CONFIG).expect("config.toml");
    PipelinePlan::from_config(&config, &modules())
}

fn step<'a>(plan: &'a PipelinePlan, name: &str) -> &'a StepPlan {
    plan.steps
        .iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("no step {name}"))
}

fn pairs(v: &[(&str, &str)]) -> Vec<(String, String)> {
    v.iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn plan_maps_each_wired_input_port_to_its_source_step_in_wire_order() {
    let p = plan();
    assert_eq!(
        step(&p, "cmp").inputs,
        pairs(&[("b", "seg_point"), ("a", "seg_box")])
    );
    assert_eq!(step(&p, "seg_point").inputs, pairs(&[("image", "src")]));
}

#[test]
fn plan_inputs_leave_out_external_inputs() {
    assert_eq!(step(&plan(), "seg_box").inputs, pairs(&[("image", "src")]));
}

#[test]
fn plan_inputs_leave_out_after_edges() {
    let p = plan();
    assert!(step(&p, "cmp").deps.contains(&"src".to_string()));
    assert!(
        step(&p, "cmp").inputs.iter().all(|(_, from)| from != "src"),
        "{:?}",
        step(&p, "cmp").inputs
    );
    assert!(step(&p, "src").inputs.is_empty());
}

fn run(params: &[(&str, &str)]) -> Event {
    Event::Run(RunRequest {
        pipeline: "vis".into(),
        outputs: vec![],
        deadline_ms: 0,
        params: pairs(params),
    })
}

fn done(step: &str) -> Event {
    Event::Status(StepStatus {
        request_id: "s-r1".into(),
        step: step.into(),
        state: StepState::Done,
        detail: String::new(),
    })
}

fn cmp_skipped_inputs(params: &[(&str, &str)]) -> Vec<String> {
    let mut s = Scheduler::new(vec![plan().to_pipeline()], "s").expect("valid pipeline");
    let mut all = s.handle(run(params), 0);
    all.extend(s.handle(done("src"), 1));
    for seg in ["seg_box", "seg_point"] {
        all.extend(s.handle(done(seg), 2));
    }
    let msgs: Vec<_> = all
        .iter()
        .filter_map(step_command)
        .filter(|m| m.step == "cmp")
        .collect();
    assert_eq!(msgs.len(), 1, "{all:?}");
    msgs[0].skipped_inputs.clone()
}

#[test]
fn config_wires_reach_the_step_command_as_skipped_inputs() {
    assert_eq!(cmp_skipped_inputs(&[("target", "box")]), strings(&["b"]));
    assert_eq!(cmp_skipped_inputs(&[("target", "point")]), strings(&["a"]));
    assert_eq!(cmp_skipped_inputs(&[]), strings(&["b"]));
}

#[test]
fn step_command_carries_skipped_inputs() {
    let action = Action::Command {
        request_id: "s-r1".into(),
        step: "cmp".into(),
        mode: Mode::Once,
        params: vec![],
        timeout_ms: 100,
        skipped_inputs: strings(&["b", "c"]),
    };
    assert_eq!(
        step_command(&action).expect("command").skipped_inputs,
        strings(&["b", "c"])
    );
}

#[test]
fn step_command_without_skipped_ports_has_empty_skipped_inputs() {
    let action = Action::Command {
        request_id: "s-r1".into(),
        step: "src".into(),
        mode: Mode::Once,
        params: vec![],
        timeout_ms: 100,
        skipped_inputs: vec![],
    };
    assert!(step_command(&action)
        .expect("command")
        .skipped_inputs
        .is_empty());
}
