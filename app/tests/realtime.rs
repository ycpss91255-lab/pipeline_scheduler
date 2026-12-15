use pipeline_scheduler_app::{
    mode_code, step_command, PipelinePlan, StepCommandMsg, MODE_CONTINUOUS, MODE_ONCE, MODE_STOP,
};
use pipeline_scheduler_contract::{ModuleSpec, PipelineConfig};
use pipeline_scheduler_core::{
    Action, Event, Mode, Outcome, RunRequest, Scheduler, StepState, StepStatus,
};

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
        [[outputs]]
        port = "mask"
        type = "demo_msgs/msg/Mask"
        "#,
    ]
    .iter()
    .map(|t| ModuleSpec::from_toml_str(t).expect("module.toml"))
    .collect()
}

const CONFIG: &str = r#"
[pipeline]
name = "vis"
mode = "on_request"
timeout_ms = 3000

[[step]]
name = "cam"
module = "camera"
mode = "realtime"

[[step]]
name = "seg"
module = "seg"

[[wire]]
from = "cam.frame"
to = "seg.image"

[[output]]
name = "mask"
from = "seg.mask"
"#;

const ALL_REALTIME_BY_DEFAULT: &str = r#"
[pipeline]
name = "live"
mode = "realtime"
timeout_ms = 3000

[[step]]
name = "cam"
module = "camera"

[[step]]
name = "seg"
module = "seg"
mode = "on_request"

[[wire]]
from = "cam.frame"
to = "seg.image"

[[output]]
name = "mask"
from = "seg.mask"
"#;

fn scheduler_from(config: &str) -> Scheduler {
    let config = PipelineConfig::from_toml_str(config).expect("config.toml");
    let pipeline = PipelinePlan::from_config(&config, &modules()).to_pipeline();
    Scheduler::new(vec![pipeline], "s").expect("valid pipeline")
}

fn scheduler() -> Scheduler {
    scheduler_from(CONFIG)
}

fn lifecycle(step: &str, mode: Mode) -> Action {
    Action::Command {
        request_id: format!("continuous-{step}"),
        step: step.to_string(),
        mode,
        params: vec![],
        timeout_ms: 0,
        skipped_inputs: vec![],
    }
}

fn commands(actions: &[Action]) -> Vec<StepCommandMsg> {
    actions.iter().filter_map(step_command).collect()
}

fn run() -> Event {
    Event::Run(RunRequest {
        pipeline: "vis".into(),
        outputs: vec![],
        deadline_ms: 0,
        params: vec![],
    })
}

fn status(request_id: &str, step: &str, state: StepState) -> Event {
    Event::Status(StepStatus {
        request_id: request_id.into(),
        step: step.into(),
        state,
        detail: String::new(),
    })
}

#[test]
fn continuous_and_stop_have_mode_codes_2_and_3() {
    assert_eq!(MODE_CONTINUOUS, 2);
    assert_eq!(MODE_STOP, 3);
    assert_eq!(mode_code(Mode::Continuous), MODE_CONTINUOUS);
    assert_eq!(mode_code(Mode::Stop), MODE_STOP);
    assert_ne!(MODE_CONTINUOUS, MODE_ONCE);
    assert_ne!(MODE_STOP, MODE_ONCE);
}

#[test]
fn continuous_command_becomes_step_command_mode_2() {
    assert_eq!(
        step_command(&lifecycle("cam", Mode::Continuous)),
        Some(StepCommandMsg {
            request_id: "continuous-cam".into(),
            step: "cam".into(),
            mode: MODE_CONTINUOUS,
            params: vec![],
            timeout_ms: 0,
            skipped_inputs: vec![],
        })
    );
}

#[test]
fn stop_command_becomes_step_command_mode_3() {
    assert_eq!(
        step_command(&lifecycle("cam", Mode::Stop)),
        Some(StepCommandMsg {
            request_id: "continuous-cam".into(),
            step: "cam".into(),
            mode: MODE_STOP,
            params: vec![],
            timeout_ms: 0,
            skipped_inputs: vec![],
        })
    );
}

#[test]
fn config_realtime_step_gets_continuous_at_startup() {
    let mut s = scheduler();
    let out = s.handle(Event::Startup, 0);
    assert_eq!(out, vec![lifecycle("cam", Mode::Continuous)]);
    assert_eq!(
        commands(&out),
        vec![StepCommandMsg {
            request_id: "continuous-cam".into(),
            step: "cam".into(),
            mode: 2,
            params: vec![],
            timeout_ms: 0,
            skipped_inputs: vec![],
        }]
    );
}

#[test]
fn config_realtime_step_gets_stop_at_shutdown() {
    let mut s = scheduler();
    s.handle(Event::Startup, 0);
    let out = s.handle(Event::Shutdown, 10);
    assert_eq!(out, vec![lifecycle("cam", Mode::Stop)]);
    assert_eq!(
        commands(&out).iter().map(|c| c.mode).collect::<Vec<_>>(),
        vec![3]
    );
}

#[test]
fn pipeline_mode_realtime_is_the_default_for_steps_without_mode() {
    let mut s = scheduler_from(ALL_REALTIME_BY_DEFAULT);
    assert_eq!(
        s.handle(Event::Startup, 0),
        vec![lifecycle("cam", Mode::Continuous)]
    );
}

#[test]
fn run_does_not_command_or_wait_for_the_realtime_step() {
    let mut s = scheduler();
    s.handle(Event::Startup, 0);
    let out = s.handle(run(), 1);
    assert_eq!(
        out[0],
        Action::Accepted {
            request_id: "s-r1".into()
        }
    );
    let steps: Vec<String> = commands(&out).into_iter().map(|c| c.step).collect();
    assert_eq!(steps, vec!["seg".to_string()]);
    assert!(
        !out.iter()
            .any(|a| matches!(a, Action::Log(r) if r.step == "cam")),
        "the realtime step is not part of the request: {out:?}"
    );
    s.handle(status("s-r1", "seg", StepState::Started), 2);
    let out = s.handle(status("s-r1", "seg", StepState::Done), 3);
    assert!(
        out.contains(&Action::Finished {
            request_id: "s-r1".into(),
            outcome: Outcome::Completed
        }),
        "{out:?}"
    );
}

#[test]
fn continuous_started_and_done_reach_the_action_log() {
    let mut s = scheduler();
    s.handle(Event::Startup, 0);
    let started = s.handle(status("continuous-cam", "cam", StepState::Started), 5);
    s.handle(Event::Shutdown, 100);
    let done = s.handle(status("continuous-cam", "cam", StepState::Done), 105);
    let logged: Vec<(String, String, StepState, u64)> = started
        .iter()
        .chain(&done)
        .filter_map(|a| match a {
            Action::Log(r) => Some((r.request_id.clone(), r.step.clone(), r.state, r.duration_ms)),
            _ => None,
        })
        .collect();
    assert_eq!(
        logged,
        vec![
            ("continuous-cam".into(), "cam".into(), StepState::Started, 0),
            ("continuous-cam".into(), "cam".into(), StepState::Done, 100),
        ]
    );
}
