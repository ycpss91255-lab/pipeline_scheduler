use pipeline_scheduler_app::PipelinePlan;
use pipeline_scheduler_contract::{ModuleSpec, PipelineConfig};
use pipeline_scheduler_core::{
    Action, Event, Outcome, RunRequest, Scheduler, StepState, StepStatus,
};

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
after = ["src"]

[[step]]
name = "seg_point"
module = "seg"
branch = "point"
after = ["src"]

[[step]]
name = "post"
module = "post"
after = ["seg_box", "seg_point"]
"#;

fn modules() -> Vec<ModuleSpec> {
    ["camera", "seg", "post"]
        .iter()
        .map(|m| {
            ModuleSpec::from_toml_str(&format!("[module]\nname = \"{m}\"\n")).expect("module.toml")
        })
        .collect()
}

fn scheduler() -> Scheduler {
    let config = PipelineConfig::from_toml_str(CONFIG).expect("config.toml");
    let plan = PipelinePlan::from_config(&config, &modules());
    Scheduler::new(vec![plan.to_pipeline()], "s").expect("valid pipeline")
}

fn run(params: &[(&str, &str)]) -> Event {
    Event::Run(RunRequest {
        pipeline: "vis".into(),
        outputs: vec![],
        deadline_ms: 0,
        params: params
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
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

fn drive(params: &[(&str, &str)]) -> Vec<Action> {
    let mut s = scheduler();
    let mut all = s.handle(run(params), 0);
    let mut t = 0;
    while let Some(step) = all
        .iter()
        .filter_map(command_step)
        .find(|c| !finished_step(&all, c))
    {
        t += 10;
        all.extend(s.handle(done(&step), t));
    }
    all
}

fn command_step(a: &Action) -> Option<String> {
    match a {
        Action::Command { step, .. } => Some(step.clone()),
        _ => None,
    }
}

fn finished_step(all: &[Action], step: &str) -> bool {
    all.iter()
        .any(|a| matches!(a, Action::Log(r) if r.step == step && r.state == StepState::Done))
}

fn commanded(all: &[Action]) -> Vec<String> {
    all.iter().filter_map(command_step).collect()
}

fn skipped(all: &[Action]) -> Vec<String> {
    all.iter()
        .filter_map(|a| match a {
            Action::Log(r) if r.state == StepState::Skipped => Some(r.step.clone()),
            _ => None,
        })
        .collect()
}

fn outcome(all: &[Action]) -> Vec<Outcome> {
    all.iter()
        .filter_map(|a| match a {
            Action::Finished { outcome, .. } => Some(*outcome),
            _ => None,
        })
        .collect()
}

#[test]
fn config_branch_selection_reaches_the_scheduler() {
    let all = drive(&[("target", "point")]);
    assert_eq!(commanded(&all), vec!["src", "seg_point", "post"], "{all:?}");
    assert_eq!(skipped(&all), vec!["seg_box"], "{all:?}");
    assert_eq!(outcome(&all), vec![Outcome::Completed]);
}

#[test]
fn config_default_branch_reaches_the_scheduler() {
    let all = drive(&[]);
    assert_eq!(commanded(&all), vec!["src", "seg_box", "post"], "{all:?}");
    assert_eq!(skipped(&all), vec!["seg_point"], "{all:?}");
    assert_eq!(outcome(&all), vec![Outcome::Completed]);
}

#[test]
fn config_value_of_no_branch_fails_the_request() {
    let all = drive(&[("target", "mask")]);
    assert!(commanded(&all).is_empty(), "{all:?}");
    assert_eq!(outcome(&all), vec![Outcome::Failed], "{all:?}");
}

#[test]
fn config_without_select_by_runs_every_step() {
    let text = CONFIG
        .replace("select_by = \"target\"\n", "")
        .replace("default_branch = \"box\"\n", "")
        .replace("branch = \"box\"\n", "")
        .replace("branch = \"point\"\n", "");
    let config = PipelineConfig::from_toml_str(&text).expect("config.toml");
    let plan = PipelinePlan::from_config(&config, &modules());
    let mut s = Scheduler::new(vec![plan.to_pipeline()], "s").expect("valid pipeline");
    let out = s.handle(run(&[]), 0);
    assert_eq!(
        out.iter().filter_map(command_step).collect::<Vec<_>>(),
        vec!["src"],
        "only src is ready first: {out:?}"
    );
    assert!(skipped(&out).is_empty(), "{out:?}");
}
