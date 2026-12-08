//! StepCommand handling without ROS (issue #2, 第二刀): a node keeps only
//! the commands for its own step (`scheduler.step`), runs once on ONCE,
//! keeps running on CONTINUOUS, stops on STOP; mode 0 or unknown is an
//! invalid message (doc/contract.md 1.2); `params` reach the node unchanged.

use pipeline_scheduler_step::command::{Action, Command, Dispatcher, Mode};

fn kv(k: &str, v: &str) -> (String, String) {
    (k.to_string(), v.to_string())
}

fn cmd(request_id: &str, step: &str, mode: u8, params: Vec<(String, String)>) -> Command {
    Command {
        request_id: request_id.to_string(),
        step: step.to_string(),
        mode,
        params,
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
fn commands_for_other_steps_are_ignored() {
    let mut d = Dispatcher::new("seg_a");
    for mode in [1, 2, 3, 0] {
        assert_eq!(d.on_command(cmd("r-1", "seg_b", mode, vec![])), Action::Ignore);
    }
    assert_eq!(d.active_request(), None);
    assert!(!d.is_continuous());
}

#[test]
fn step_name_must_match_exactly() {
    let mut d = Dispatcher::new("seg_a");
    for other in ["seg_a ", "SEG_A", "seg", "seg_a/x", ""] {
        assert_eq!(
            d.on_command(cmd("r-1", other, 1, vec![])),
            Action::Ignore,
            "step {other:?}"
        );
    }
}

#[test]
fn mode_zero_or_unknown_for_own_step_is_invalid_and_runs_nothing() {
    let mut d = Dispatcher::new("seg_a");
    for mode in [0u8, 4, 200] {
        match d.on_command(cmd("r-1", "seg_a", mode, vec![])) {
            Action::Invalid(reason) => {
                assert!(reason.contains("mode"), "reason names the mode: {reason}")
            }
            other => panic!("mode {mode}: expected Invalid, got {other:?}"),
        }
        assert_eq!(d.active_request(), None);
    }
}

#[test]
fn once_runs_with_request_id_and_params_unchanged() {
    let mut d = Dispatcher::new("seg_a");
    let params = vec![kv("storage_level", "2"), kv("b", ""), kv("storage_level", "3")];
    assert_eq!(
        d.on_command(cmd("r-000042", "seg_a", 1, params.clone())),
        Action::RunOnce {
            request_id: "r-000042".to_string(),
            params,
        }
    );
    assert_eq!(d.active_request(), Some("r-000042"));
    assert!(!d.is_continuous());
}

#[test]
fn once_finished_returns_to_idle() {
    let mut d = Dispatcher::new("seg_a");
    d.on_command(cmd("r-1", "seg_a", 1, vec![]));
    d.once_finished();
    assert_eq!(d.active_request(), None);
}

#[test]
fn continuous_keeps_the_starting_request_id() {
    let mut d = Dispatcher::new("seg_a");
    let params = vec![kv("storage_level", "1")];
    assert_eq!(
        d.on_command(cmd("r-7", "seg_a", 2, params.clone())),
        Action::StartContinuous {
            request_id: "r-7".to_string(),
            params,
        }
    );
    assert!(d.is_continuous());
    // Every iteration reports under the request that started it (G6).
    assert_eq!(d.active_request(), Some("r-7"));
    // Commands for other steps do not disturb it.
    d.on_command(cmd("r-8", "seg_b", 3, vec![]));
    assert_eq!(d.active_request(), Some("r-7"));
    assert!(d.is_continuous());
}

#[test]
fn stop_ends_continuous_mode() {
    let mut d = Dispatcher::new("seg_a");
    d.on_command(cmd("r-7", "seg_a", 2, vec![]));
    assert_eq!(d.on_command(cmd("r-7", "seg_a", 3, vec![])), Action::Stop);
    assert!(!d.is_continuous());
    assert_eq!(d.active_request(), None);
}

#[test]
fn once_during_continuous_is_invalid_and_keeps_continuous() {
    let mut d = Dispatcher::new("seg_a");
    d.on_command(cmd("r-7", "seg_a", 2, vec![]));
    match d.on_command(cmd("r-8", "seg_a", 1, vec![])) {
        Action::Invalid(_) => {}
        other => panic!("expected Invalid, got {other:?}"),
    }
    assert!(d.is_continuous());
    assert_eq!(d.active_request(), Some("r-7"));
}

#[test]
fn stop_when_idle_is_ignored() {
    let mut d = Dispatcher::new("seg_a");
    assert_eq!(d.on_command(cmd("r-1", "seg_a", 3, vec![])), Action::Ignore);
    assert_eq!(d.active_request(), None);
    assert!(!d.is_continuous());
}
