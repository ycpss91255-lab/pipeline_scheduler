//! StepCommand handling without ROS (issue #2, 第二刀; doc/contract.md 1.2).
//!
//! A node keeps only the commands for its own step (`scheduler.step`). The
//! dispatcher keeps one run per request_id and returns the `StepStatus`es to
//! publish, so the ROS layer does no bookkeeping of its own:
//! - ONCE: STARTED now; DONE / FAILED / TIMEOUT when the node finishes it.
//!   Several ONCE requests run side by side, each reported on its own.
//! - CONTINUOUS: STARTED under the starting request_id (G6); a new
//!   CONTINUOUS ends the old run with DONE and restarts under the new
//!   request_id; STOP reports DONE for it; ONCE meanwhile fails
//!   ("step is running continuously").
//! - mode 0 / unknown for this step: FAILED, detail "invalid mode <n>".
//! - STOP while idle or while only ONCE runs: ignored.
//!
//! Time is passed in (fake clock): `Duration` since the clock's epoch.

use std::time::Duration;

use pipeline_scheduler_step::command::{Action, Command, Dispatcher, Mode, Outcome};
use pipeline_scheduler_step::status::{State, Status};

const T0: Duration = Duration::from_secs(1_796_745_600);

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn kv(k: &str, v: &str) -> (String, String) {
    (k.to_string(), v.to_string())
}

fn cmd(request_id: &str, step: &str, mode: u8, params: Vec<(String, String)>) -> Command {
    Command {
        request_id: request_id.to_string(),
        step: step.to_string(),
        mode,
        params,
        timeout_ms: 1000,
    }
}

fn status(request_id: &str, state: State, detail: &str, duration_ms: u32, stamp: Duration) -> Status {
    Status {
        request_id: request_id.to_string(),
        step: "seg_a".to_string(),
        state,
        detail: detail.to_string(),
        duration_ms,
        stamp,
    }
}

#[test]
fn mode_codes_match_step_command_constants() {
    assert_eq!(Mode::from_msg(1), Some(Mode::Once));
    assert_eq!(Mode::from_msg(2), Some(Mode::Continuous));
    assert_eq!(Mode::from_msg(3), Some(Mode::Stop));
    assert_eq!(Mode::from_msg(0), None, "0 = unset is invalid");
    assert_eq!(Mode::from_msg(4), None);
    assert_eq!(Mode::from_msg(255), None);
}

#[test]
fn commands_for_other_steps_are_ignored_without_status() {
    let mut d = Dispatcher::new("seg_a");
    for mode in [1, 2, 3, 0] {
        let h = d.on_command(cmd("r-1", "seg_b", mode, vec![]), T0);
        assert_eq!(h.action, Action::Ignore);
        assert!(h.statuses.is_empty(), "{:?}", h.statuses);
    }
    assert!(d.once_requests().is_empty());
    assert_eq!(d.continuous_request(), None);
}

#[test]
fn step_name_must_match_exactly() {
    let mut d = Dispatcher::new("seg_a");
    for other in ["seg_a ", "SEG_A", "seg", "seg_a/x", ""] {
        let h = d.on_command(cmd("r-1", other, 1, vec![]), T0);
        assert_eq!(h.action, Action::Ignore, "step {other:?}");
        assert!(h.statuses.is_empty());
    }
}

#[test]
fn invalid_mode_for_own_step_reports_failed() {
    let mut d = Dispatcher::new("seg_a");
    for mode in [0u8, 4, 200] {
        let h = d.on_command(cmd("r-1", "seg_a", mode, vec![]), T0);
        assert!(matches!(h.action, Action::Invalid(_)), "mode {mode}: {:?}", h.action);
        assert_eq!(h.statuses.len(), 1, "{:?}", h.statuses);
        let s = &h.statuses[0];
        assert_eq!(s.state, State::Failed);
        assert_eq!(s.request_id, "r-1");
        assert_eq!(s.step, "seg_a");
        assert!(
            s.detail.contains(&format!("invalid mode {mode}")),
            "detail: {}",
            s.detail
        );
        assert_eq!(s.duration_ms, 0);
        assert_eq!(s.stamp, T0);
        assert!(d.once_requests().is_empty());
        assert_eq!(d.continuous_request(), None);
    }
}

#[test]
fn once_reports_started_and_runs_with_params_unchanged() {
    let mut d = Dispatcher::new("seg_a");
    let params = vec![kv("storage_level", "2"), kv("b", ""), kv("storage_level", "3")];
    let h = d.on_command(cmd("r-000042", "seg_a", 1, params.clone()), T0);
    assert_eq!(
        h.action,
        Action::RunOnce {
            request_id: "r-000042".to_string(),
            params,
        }
    );
    assert_eq!(h.statuses, vec![status("r-000042", State::Started, "", 0, T0)]);
    assert_eq!(d.once_requests(), vec!["r-000042"]);
    assert!(!d.is_continuous());
}

#[test]
fn finishing_once_reports_done_and_returns_to_idle() {
    let mut d = Dispatcher::new("seg_a");
    d.on_command(cmd("r-1", "seg_a", 1, vec![]), T0);
    assert_eq!(
        d.finish("r-1", Outcome::Done, T0 + ms(1500)),
        Some(status("r-1", State::Done, "", 1500, T0 + ms(1500)))
    );
    assert!(d.once_requests().is_empty());
}

#[test]
fn finishing_once_failed_or_timeout_carries_the_reason() {
    let mut d = Dispatcher::new("seg_a");
    d.on_command(cmd("r-1", "seg_a", 1, vec![]), T0);
    d.on_command(cmd("r-2", "seg_a", 1, vec![]), T0);
    assert_eq!(
        d.finish("r-1", Outcome::Failed("input 'data' has no message".into()), T0 + ms(12)),
        Some(status("r-1", State::Failed, "input 'data' has no message", 12, T0 + ms(12)))
    );
    assert_eq!(
        d.finish("r-2", Outcome::Timeout("no result within 30 ms".into()), T0 + ms(30)),
        Some(status("r-2", State::Timeout, "no result within 30 ms", 30, T0 + ms(30)))
    );
}

#[test]
fn finishing_unknown_or_finished_request_reports_nothing() {
    let mut d = Dispatcher::new("seg_a");
    assert_eq!(d.finish("r-x", Outcome::Done, T0), None);
    d.on_command(cmd("r-1", "seg_a", 1, vec![]), T0);
    assert!(d.finish("r-1", Outcome::Done, T0 + ms(1)).is_some());
    assert_eq!(d.finish("r-1", Outcome::Done, T0 + ms(2)), None, "reported once only");
}

#[test]
fn concurrent_once_requests_run_and_report_separately() {
    let mut d = Dispatcher::new("seg_a");
    let h1 = d.on_command(cmd("r-1", "seg_a", 1, vec![kv("k", "1")]), T0);
    let h2 = d.on_command(cmd("r-2", "seg_a", 1, vec![kv("k", "2")]), T0 + ms(10));
    assert!(matches!(h1.action, Action::RunOnce { ref request_id, .. } if request_id == "r-1"));
    assert!(matches!(h2.action, Action::RunOnce { ref request_id, .. } if request_id == "r-2"));
    assert_eq!(h1.statuses, vec![status("r-1", State::Started, "", 0, T0)]);
    assert_eq!(h2.statuses, vec![status("r-2", State::Started, "", 0, T0 + ms(10))]);
    assert_eq!(d.once_requests(), vec!["r-1", "r-2"]);

    // Finished in the other order: each keeps its own start time.
    assert_eq!(
        d.finish("r-2", Outcome::Done, T0 + ms(30)),
        Some(status("r-2", State::Done, "", 20, T0 + ms(30)))
    );
    assert_eq!(d.once_requests(), vec!["r-1"]);
    assert_eq!(
        d.finish("r-1", Outcome::Done, T0 + ms(50)),
        Some(status("r-1", State::Done, "", 50, T0 + ms(50)))
    );
    assert!(d.once_requests().is_empty());
}

#[test]
fn stop_during_once_is_ignored() {
    let mut d = Dispatcher::new("seg_a");
    d.on_command(cmd("r-1", "seg_a", 1, vec![]), T0);
    let h = d.on_command(cmd("r-1", "seg_a", 3, vec![]), T0 + ms(5));
    assert_eq!(h.action, Action::Ignore);
    assert!(h.statuses.is_empty());
    assert_eq!(d.once_requests(), vec!["r-1"]);
    assert_eq!(
        d.finish("r-1", Outcome::Done, T0 + ms(9)),
        Some(status("r-1", State::Done, "", 9, T0 + ms(9)))
    );
}

#[test]
fn stop_when_idle_is_ignored() {
    let mut d = Dispatcher::new("seg_a");
    let h = d.on_command(cmd("r-1", "seg_a", 3, vec![]), T0);
    assert_eq!(h.action, Action::Ignore);
    assert!(h.statuses.is_empty());
    assert_eq!(d.continuous_request(), None);
}

#[test]
fn continuous_reports_started_and_keeps_the_starting_request_id() {
    let mut d = Dispatcher::new("seg_a");
    let params = vec![kv("storage_level", "1")];
    let h = d.on_command(cmd("r-7", "seg_a", 2, params.clone()), T0);
    assert_eq!(
        h.action,
        Action::StartContinuous {
            request_id: "r-7".to_string(),
            params,
        }
    );
    assert_eq!(h.statuses, vec![status("r-7", State::Started, "", 0, T0)]);
    assert!(d.is_continuous());
    assert_eq!(d.continuous_request(), Some("r-7"));
    // Commands for other steps do not disturb it.
    d.on_command(cmd("r-8", "seg_b", 3, vec![]), T0 + ms(1));
    assert_eq!(d.continuous_request(), Some("r-7"));
}

#[test]
fn once_during_continuous_is_invalid_and_keeps_continuous() {
    let mut d = Dispatcher::new("seg_a");
    d.on_command(cmd("r-7", "seg_a", 2, vec![]), T0);
    let h = d.on_command(cmd("r-8", "seg_a", 1, vec![]), T0 + ms(1));
    assert!(matches!(h.action, Action::Invalid(_)), "{:?}", h.action);
    // The ONCE request fails; the continuous run is not reported on.
    assert_eq!(
        h.statuses,
        vec![status("r-8", State::Failed, "step is running continuously", 0, T0 + ms(1))]
    );
    assert!(d.is_continuous());
    assert_eq!(d.continuous_request(), Some("r-7"));
    assert!(d.once_requests().is_empty());
}

#[test]
fn stop_reports_done_for_the_continuous_request_then_stops() {
    let mut d = Dispatcher::new("seg_a");
    d.on_command(cmd("r-7", "seg_a", 2, vec![]), T0);
    let h = d.on_command(cmd("r-7", "seg_a", 3, vec![]), T0 + ms(500));
    assert_eq!(h.action, Action::Stop);
    assert_eq!(h.statuses, vec![status("r-7", State::Done, "", 500, T0 + ms(500))]);
    assert!(!d.is_continuous());
    assert_eq!(d.continuous_request(), None);
}

#[test]
fn continuous_again_restarts_under_the_new_request_id() {
    let mut d = Dispatcher::new("seg_a");
    d.on_command(cmd("r-7", "seg_a", 2, vec![]), T0);
    let h = d.on_command(cmd("r-9", "seg_a", 2, vec![kv("k", "v")]), T0 + ms(100));
    assert_eq!(
        h.action,
        Action::StartContinuous {
            request_id: "r-9".to_string(),
            params: vec![kv("k", "v")],
        }
    );
    // The replaced run ends with DONE, then the new one starts.
    assert_eq!(
        h.statuses,
        vec![
            status("r-7", State::Done, "", 100, T0 + ms(100)),
            status("r-9", State::Started, "", 0, T0 + ms(100)),
        ]
    );
    assert_eq!(d.continuous_request(), Some("r-9"));
    // The duration of the restarted run counts from the restart.
    let h = d.on_command(cmd("r-9", "seg_a", 3, vec![]), T0 + ms(150));
    assert_eq!(h.statuses, vec![status("r-9", State::Done, "", 50, T0 + ms(150))]);
}

// --- input pairing (coordinator decision on #2) --------------------------------
// StepCommand.timeout_ms is how long this step may take (min of the step
// timeout and the request's remaining time); a ONCE waits for its inputs
// at most that long (see tests/inputs.rs). CONTINUOUS does not wait for
// pairing: it starts at once and the node processes inputs as they come.

#[test]
fn continuous_does_not_wait_for_inputs() {
    let mut d = Dispatcher::new("seg_a");
    let mut c = cmd("r-7", "seg_a", 2, vec![]);
    c.timeout_ms = 0;
    let h = d.on_command(c, T0);
    assert!(matches!(h.action, Action::StartContinuous { ref request_id, .. } if request_id == "r-7"));
    assert_eq!(h.statuses, vec![status("r-7", State::Started, "", 0, T0)]);
}
