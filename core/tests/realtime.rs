mod common;

use common::*;
use pipeline_scheduler_core::{
    Action, Event, Mode, Outcome, Pipeline, Scheduler, StepOpts, StepState, StepStatus,
};

fn rt() -> StepOpts {
    StepOpts::new().realtime()
}

fn rt_pipeline() -> Pipeline {
    Pipeline::new(P, 1000)
        .step_with("cam", &[], rt())
        .step("seg", &["cam"])
        .step_with("imu", &[], rt())
        .step("fuse", &["seg", "imu"])
        .output("seg", "seg")
        .output("fused", "fuse")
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

fn steps_of(out: &[Action]) -> Vec<String> {
    out.iter()
        .filter_map(|a| match a {
            Action::Command { step, .. } => Some(step.clone()),
            _ => None,
        })
        .collect()
}

fn module_status(request_id: &str, step: &str, state: StepState, detail: &str) -> Event {
    Event::Status(StepStatus {
        request_id: request_id.into(),
        step: step.into(),
        state,
        detail: detail.into(),
    })
}

#[test]
fn startup_sends_continuous_to_each_realtime_step() {
    let mut s = scheduler(rt_pipeline());
    let out = s.handle(Event::Startup, 0);
    assert_eq!(
        out,
        vec![
            lifecycle("cam", Mode::Continuous),
            lifecycle("imu", Mode::Continuous)
        ]
    );
}

#[test]
fn startup_without_realtime_steps_does_nothing() {
    let mut s = scheduler(chain_pipeline());
    assert!(s.handle(Event::Startup, 0).is_empty());
}

#[test]
fn startup_covers_realtime_steps_of_every_pipeline() {
    let mut s = Scheduler::new(vec![
        Pipeline::new("p1", 1000)
            .step_with("cam", &[], rt())
            .step("seg", &["cam"]),
        Pipeline::new("p2", 1000)
            .step("load", &[])
            .step_with("lidar", &["load"], rt()),
    ])
    .expect("valid pipelines");
    let out = s.handle(Event::Startup, 0);
    assert_eq!(
        out,
        vec![
            lifecycle("cam", Mode::Continuous),
            lifecycle("lidar", Mode::Continuous)
        ]
    );
}

#[test]
fn startup_opens_no_request_and_no_deadline() {
    let mut s = scheduler(rt_pipeline());
    s.handle(Event::Startup, 0);
    assert_eq!(s.next_deadline(), None);
    assert!(s.handle(Event::Tick, 1_000_000).is_empty());
}

#[test]
fn shutdown_stops_each_continuous_step_with_the_same_request_id() {
    let mut s = scheduler(rt_pipeline());
    s.handle(Event::Startup, 0);
    let out = s.handle(Event::Shutdown, 500);
    assert_eq!(
        out,
        vec![lifecycle("cam", Mode::Stop), lifecycle("imu", Mode::Stop)]
    );
}

#[test]
fn shutdown_without_startup_sends_nothing() {
    let mut s = scheduler(rt_pipeline());
    assert!(s.handle(Event::Shutdown, 0).is_empty());
}

#[test]
fn continuous_started_is_logged() {
    let mut s = scheduler(rt_pipeline());
    s.handle(Event::Startup, 0);
    let out = s.handle(status("continuous-cam", "cam", StepState::Started), 5);
    assert_eq!(
        out,
        vec![Action::Log(rec(
            "continuous-cam",
            "cam",
            StepState::Started,
            0
        ))]
    );
}

#[test]
fn continuous_done_is_logged_with_time_since_started() {
    let mut s = scheduler(rt_pipeline());
    s.handle(Event::Startup, 0);
    s.handle(status("continuous-cam", "cam", StepState::Started), 5);
    s.handle(Event::Shutdown, 900);
    let out = s.handle(
        module_status("continuous-cam", "cam", StepState::Done, "stopped"),
        905,
    );
    assert_eq!(
        out,
        vec![Action::Log(rec_detail(
            "continuous-cam",
            "cam",
            StepState::Done,
            900,
            "stopped"
        ))]
    );
}

#[test]
fn run_does_not_command_realtime_steps_and_treats_them_as_ready() {
    let mut s = scheduler(rt_pipeline());
    s.handle(Event::Startup, 0);
    s.handle(status("continuous-cam", "cam", StepState::Started), 0);
    s.handle(status("continuous-imu", "imu", StepState::Started), 0);
    let out = s.handle(run(&[], 0), 10);
    assert_eq!(steps_of(&out), vec!["seg"]);
    assert!(out.contains(&Action::Command {
        request_id: "r1".into(),
        step: "seg".into(),
        mode: Mode::Once,
        params: vec![],
        timeout_ms: 1000,
        skipped_inputs: vec![],
    }));
    let out = s.handle(status("r1", "seg", StepState::Done), 20);
    assert_eq!(steps_of(&out), vec!["fuse"]);
    let out = s.handle(status("r1", "fuse", StepState::Done), 30);
    assert_eq!(finished_in(&out, "r1"), vec![Outcome::Completed]);
}

#[test]
fn run_does_not_wait_for_realtime_step_that_has_not_started() {
    let mut s = scheduler(rt_pipeline());
    s.handle(Event::Startup, 0);
    let out = s.handle(run(&["seg"], 0), 1);
    assert_eq!(steps_of(&out), vec!["seg"]);
    let out = s.handle(status("r1", "seg", StepState::Done), 2);
    assert_eq!(finished_in(&out, "r1"), vec![Outcome::Completed]);
}

#[test]
fn run_never_logs_realtime_steps() {
    let mut h = Harness::new(rt_pipeline());
    h.sched.handle(Event::Startup, 0);
    h.send(run(&["seg"], 0));
    h.advance_to(100);
    assert_eq!(h.finished("r1"), vec![Outcome::Completed]);
    let log = h.log("r1");
    assert!(
        log.iter().all(|r| r.step != "cam" && r.step != "imu"),
        "realtime steps belong to no request: {log:?}"
    );
    assert!(
        log.iter()
            .any(|r| r.step == "fuse" && r.state == StepState::Skipped),
        "{log:?}"
    );
    assert_eq!(h.command_count("r1", "cam"), 0);
    assert_eq!(h.command_count("r1", "imu"), 0);
}

#[test]
fn run_completes_all_on_request_steps_with_full_outputs() {
    let mut h = Harness::new(rt_pipeline());
    h.sched.handle(Event::Startup, 0);
    h.send(run(&[], 0));
    h.advance_to(100);
    assert_eq!(h.commands("r1"), vec!["seg", "fuse"]);
    assert_eq!(h.finished("r1"), vec![Outcome::Completed]);
}

#[test]
fn continuous_status_does_not_touch_requests() {
    let mut s = scheduler(rt_pipeline());
    s.handle(Event::Startup, 0);
    s.handle(run(&["seg"], 0), 0);
    let out = s.handle(status("continuous-cam", "cam", StepState::Started), 3);
    assert_eq!(
        out,
        vec![Action::Log(rec(
            "continuous-cam",
            "cam",
            StepState::Started,
            0
        ))]
    );
    let out = s.handle(status("r1", "seg", StepState::Done), 4);
    assert_eq!(finished_in(&out, "r1"), vec![Outcome::Completed]);
}
