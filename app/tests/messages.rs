use pipeline_scheduler_app::{
    mode_code, run_response, step_command, RunResponseMsg, StepCommandMsg, MODE_ONCE,
};
use pipeline_scheduler_core::{Action, LogRecord, Mode, Outcome, StepState};

fn command() -> Action {
    Action::Command {
        request_id: "r3".into(),
        step: "seg_a".into(),
        mode: Mode::Once,
        params: vec![
            ("storage_level".into(), "2".into()),
            ("cmp_mode".into(), "fast".into()),
        ],
        timeout_ms: 800,
        skipped_inputs: vec![],
    }
}

#[test]
fn once_is_mode_code_1() {
    assert_eq!(MODE_ONCE, 1);
    assert_eq!(mode_code(Mode::Once), 1);
}

#[test]
fn command_becomes_step_command() {
    assert_eq!(
        step_command(&command()),
        Some(StepCommandMsg {
            request_id: "r3".into(),
            step: "seg_a".into(),
            mode: 1,
            params: vec![
                ("storage_level".into(), "2".into()),
                ("cmp_mode".into(), "fast".into())
            ],
            timeout_ms: 800,
            skipped_inputs: vec![],
        })
    );
}

#[test]
fn command_timeout_saturates_at_u32_max() {
    let mut big = command();
    if let Action::Command { timeout_ms, .. } = &mut big {
        *timeout_ms = u64::from(u32::MAX) + 1;
    }
    assert_eq!(step_command(&big).map(|m| m.timeout_ms), Some(u32::MAX));
}

#[test]
fn accepted_becomes_accepted_response() {
    assert_eq!(
        run_response(&Action::Accepted {
            request_id: "r3".into()
        }),
        Some(RunResponseMsg {
            request_id: "r3".into(),
            accepted: true,
            reason: String::new()
        })
    );
}

#[test]
fn rejected_becomes_refusal_with_empty_request_id() {
    assert_eq!(
        run_response(&Action::Rejected {
            reason: "unknown pipeline 'x'".into()
        }),
        Some(RunResponseMsg {
            request_id: String::new(),
            accepted: false,
            reason: "unknown pipeline 'x'".into()
        })
    );
}

#[test]
fn other_actions_map_to_nothing() {
    let log = Action::Log(LogRecord {
        request_id: "r3".into(),
        step: "seg_a".into(),
        state: StepState::Done,
        duration_ms: 1,
        detail: String::new(),
    });
    let finished = Action::Finished {
        request_id: "r3".into(),
        outcome: Outcome::Completed,
    };
    let accepted = Action::Accepted {
        request_id: "r3".into(),
    };

    assert_eq!(run_response(&command()), None);
    assert_eq!(run_response(&log), None);
    assert_eq!(run_response(&finished), None);
    assert_eq!(step_command(&accepted), None);
    assert_eq!(step_command(&log), None);
    assert_eq!(step_command(&finished), None);
}
