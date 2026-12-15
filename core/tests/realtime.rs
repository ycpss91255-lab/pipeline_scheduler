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
    let mut s = Scheduler::new(
        vec![
            Pipeline::new("p1", 1000)
                .step_with("cam", &[], rt())
                .step("seg", &["cam"]),
            Pipeline::new("p2", 1000)
                .step("load", &[])
                .step_with("lidar", &["load"], rt()),
        ],
        "s",
    )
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
fn continuous_deadline_tracks_pending_steps_until_all_have_started() {
    let mut s = scheduler(rt_pipeline());
    s.handle(Event::Startup, 75);
    assert_eq!(s.next_deadline(), Some(1075));
    s.handle(run(&["seg"], 200), 100);
    assert_eq!(s.next_deadline(), Some(300));
    s.handle(Event::Tick, 300);
    assert_eq!(s.next_deadline(), Some(1075));
    s.handle(Event::Tick, 1075);
    assert_eq!(s.next_deadline(), Some(2075));
    s.handle(status("continuous-cam", "cam", StepState::Started), 1100);
    assert_eq!(s.next_deadline(), Some(2075));
    s.handle(status("continuous-imu", "imu", StepState::Started), 1200);
    assert_eq!(s.next_deadline(), None);
}

#[test]
fn continuous_retries_every_second_only_for_steps_awaiting_started() {
    let mut s = scheduler(rt_pipeline());
    s.handle(Event::Startup, 75);
    assert!(s.handle(Event::Tick, 1074).is_empty());
    assert_eq!(
        s.handle(Event::Tick, 1075),
        vec![
            lifecycle("cam", Mode::Continuous),
            lifecycle("imu", Mode::Continuous)
        ]
    );
    s.handle(status("continuous-cam", "cam", StepState::Started), 1100);
    assert!(s.handle(Event::Tick, 2074).is_empty());
    assert_eq!(
        s.handle(Event::Tick, 2075),
        vec![lifecycle("imu", Mode::Continuous)]
    );
    s.handle(status("continuous-imu", "imu", StepState::Started), 2100);
    for now in [3075, 4075, 5075] {
        assert!(s.handle(Event::Tick, now).is_empty());
    }
}

#[test]
fn continuous_retries_add_no_logs_and_started_reports_each_steps_resends() {
    let mut s = scheduler(rt_pipeline());
    s.handle(Event::Startup, 0);
    for (now, step, detail) in [(1000, "cam", "resends=1"), (2000, "imu", "resends=2")] {
        let retry = s.handle(Event::Tick, now);
        assert!(retry.iter().all(|a| !matches!(a, Action::Log(_))));
        let id = format!("continuous-{step}");
        let started = s.handle(status(&id, step, StepState::Started), now + 5);
        let record = rec_detail(&id, step, StepState::Started, 0, detail);
        assert_eq!(started, vec![Action::Log(record)]);
    }
}

#[test]
fn continuous_retries_stop_on_any_matching_status_without_started() {
    for state in [
        StepState::Done,
        StepState::Failed,
        StepState::Timeout,
        StepState::Skipped,
    ] {
        let mut s = scheduler(rt_pipeline());
        s.handle(Event::Startup, 0);
        s.handle(status("continuous-imu", "cam", state), 500);
        assert_eq!(steps_of(&s.handle(Event::Tick, 1000)), ["cam", "imu"]);
        s.handle(status("continuous-cam", "cam", state), 1100);
        assert_eq!(
            s.handle(Event::Tick, 2000),
            vec![lifecycle("imu", Mode::Continuous)],
            "{state:?}"
        );
    }
}

#[test]
fn continuous_failed_without_started_clears_retry_deadline() {
    let mut s = scheduler(rt_pipeline());
    s.handle(Event::Startup, 0);
    s.handle(status("continuous-imu", "imu", StepState::Started), 5);
    assert_eq!(s.next_deadline(), Some(1000));
    s.handle(status("continuous-cam", "cam", StepState::Failed), 10);
    assert_eq!(s.next_deadline(), None);
}

#[test]
fn continuous_first_status_without_started_logs_resends_and_module_detail() {
    let mut s = scheduler(rt_pipeline());
    s.handle(Event::Startup, 0);
    s.handle(Event::Tick, 1000);
    for (step, state, detail, expected) in [
        ("cam", StepState::Done, "", "resends=1"),
        ("imu", StepState::Failed, "offline", "resends=1; offline"),
    ] {
        let id = format!("continuous-{step}");
        let out = s.handle(module_status(&id, step, state, detail), 1100);
        let record = rec_detail(&id, step, state, 1100, expected);
        assert_eq!(out, vec![Action::Log(record)]);
    }
}

#[test]
fn continuous_started_after_resend_keeps_module_detail() {
    let mut s = scheduler(rt_pipeline());
    s.handle(Event::Startup, 0);
    s.handle(Event::Tick, 1000);
    let out = s.handle(
        module_status("continuous-cam", "cam", StepState::Started, "warm"),
        1100,
    );
    let record = rec_detail(
        "continuous-cam",
        "cam",
        StepState::Started,
        0,
        "resends=1; warm",
    );
    assert_eq!(out, vec![Action::Log(record)]);
}

#[test]
fn continuous_started_after_done_is_not_logged() {
    let mut s = scheduler(rt_pipeline());
    s.handle(Event::Startup, 0);
    s.handle(status("continuous-cam", "cam", StepState::Done), 500);
    let out = s.handle(status("continuous-cam", "cam", StepState::Started), 600);
    assert!(out.is_empty(), "late STARTED must not log: {out:?}");
}

#[test]
fn continuous_second_done_has_no_resends_and_counts_from_first_command() {
    let mut s = scheduler(rt_pipeline());
    s.handle(Event::Startup, 100);
    s.handle(Event::Tick, 1100);
    s.handle(status("continuous-cam", "cam", StepState::Done), 1200);
    let out = s.handle(
        module_status("continuous-cam", "cam", StepState::Done, "stopped"),
        1600,
    );
    let record = rec_detail("continuous-cam", "cam", StepState::Done, 1500, "stopped");
    assert_eq!(out, vec![Action::Log(record)]);
}

#[test]
fn continuous_warns_every_ten_resends_and_keeps_retrying_without_logging() {
    let mut s = scheduler(rt_pipeline());
    s.handle(Event::Startup, 0);
    s.handle(status("continuous-imu", "imu", StepState::Started), 5);
    for n in 1..=21 {
        let out = s.handle(Event::Tick, n * 1000);
        let mut expected = vec![lifecycle("cam", Mode::Continuous)];
        if matches!(n, 10 | 20) {
            expected.push(Action::WarnContinuousRetry {
                step: "cam".into(),
                resends: n,
            });
        }
        assert_eq!(out, expected, "resend {n}");
    }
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
        vec![Action::Log(rec_detail(
            "continuous-cam",
            "cam",
            StepState::Started,
            0,
            "resends=0"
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
        request_id: "s-r1".into(),
        step: "seg".into(),
        mode: Mode::Once,
        params: vec![],
        timeout_ms: 1000,
        skipped_inputs: vec![],
    }));
    let out = s.handle(status("s-r1", "seg", StepState::Done), 20);
    assert_eq!(steps_of(&out), vec!["fuse"]);
    let out = s.handle(status("s-r1", "fuse", StepState::Done), 30);
    assert_eq!(finished_in(&out, "s-r1"), vec![Outcome::Completed]);
}

#[test]
fn run_does_not_wait_for_realtime_step_that_has_not_started() {
    let mut s = scheduler(rt_pipeline());
    s.handle(Event::Startup, 0);
    let out = s.handle(run(&["seg"], 0), 1);
    assert_eq!(steps_of(&out), vec!["seg"]);
    let out = s.handle(status("s-r1", "seg", StepState::Done), 2);
    assert_eq!(finished_in(&out, "s-r1"), vec![Outcome::Completed]);
}

#[test]
fn run_never_logs_realtime_steps() {
    let mut h = Harness::new(rt_pipeline());
    h.sched.handle(Event::Startup, 0);
    h.send(run(&["seg"], 0));
    h.advance_to(100);
    assert_eq!(h.finished("s-r1"), vec![Outcome::Completed]);
    let log = h.log("s-r1");
    assert!(
        log.iter().all(|r| r.step != "cam" && r.step != "imu"),
        "realtime steps belong to no request: {log:?}"
    );
    assert!(
        log.iter()
            .any(|r| r.step == "fuse" && r.state == StepState::Skipped),
        "{log:?}"
    );
    assert_eq!(h.command_count("s-r1", "cam"), 0);
    assert_eq!(h.command_count("s-r1", "imu"), 0);
}

#[test]
fn run_completes_all_on_request_steps_with_full_outputs() {
    let mut h = Harness::new(rt_pipeline());
    h.sched.handle(Event::Startup, 0);
    h.send(run(&[], 0));
    h.advance_to(100);
    assert_eq!(h.commands("s-r1"), vec!["seg", "fuse"]);
    assert_eq!(h.finished("s-r1"), vec![Outcome::Completed]);
}

#[test]
fn continuous_status_does_not_touch_requests() {
    let mut s = scheduler(rt_pipeline());
    s.handle(Event::Startup, 0);
    s.handle(run(&["seg"], 0), 0);
    let out = s.handle(status("continuous-cam", "cam", StepState::Started), 3);
    assert_eq!(
        out,
        vec![Action::Log(rec_detail(
            "continuous-cam",
            "cam",
            StepState::Started,
            0,
            "resends=0"
        ))]
    );
    let out = s.handle(status("s-r1", "seg", StepState::Done), 4);
    assert_eq!(finished_in(&out, "s-r1"), vec![Outcome::Completed]);
}
