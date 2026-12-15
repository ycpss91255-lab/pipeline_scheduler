use pipeline_scheduler_app::RequestPipelines;
use pipeline_scheduler_core::{Action, LogRecord, Mode, Outcome, StepState};

fn accepted(id: &str) -> Action {
    Action::Accepted {
        request_id: id.into(),
    }
}

fn command(id: &str) -> Action {
    Action::Command {
        request_id: id.into(),
        step: "a".into(),
        mode: Mode::Once,
        params: vec![],
        timeout_ms: 1000,
        skipped_inputs: vec![],
    }
}

fn finished(id: &str) -> Action {
    Action::Finished {
        request_id: id.into(),
        outcome: Outcome::Completed,
    }
}

fn log(id: &str) -> Action {
    Action::Log(LogRecord {
        request_id: id.into(),
        step: "a".into(),
        state: StepState::Done,
        duration_ms: 1,
        detail: String::new(),
    })
}

#[test]
fn unknown_request_has_no_pipeline() {
    assert_eq!(RequestPipelines::default().pipeline_of("s-r1"), None);
}

#[test]
fn accepted_run_is_remembered() {
    let mut r = RequestPipelines::default();
    r.on_run("vis", &[accepted("s-r1"), command("s-r1")]);
    r.on_run("other", &[accepted("s-r2")]);
    assert_eq!(r.pipeline_of("s-r1"), Some("vis"));
    assert_eq!(r.pipeline_of("s-r2"), Some("other"));
}

#[test]
fn rejected_run_is_not_remembered() {
    let mut r = RequestPipelines::default();
    r.on_run(
        "vis",
        &[Action::Rejected {
            reason: "unknown output 'x'".into(),
        }],
    );
    assert!(r.is_empty());
}

#[test]
fn finished_request_is_forgotten() {
    let mut r = RequestPipelines::default();
    r.on_run("vis", &[accepted("s-r1")]);
    r.on_run("vis", &[accepted("s-r2")]);
    let batch = [log("s-r1"), finished("s-r1")];
    assert_eq!(r.pipeline_of("s-r1"), Some("vis"));
    r.forget_finished(&batch);
    assert_eq!(r.pipeline_of("s-r1"), None);
    assert_eq!(r.pipeline_of("s-r2"), Some("vis"));
    assert_eq!(r.len(), 1);
}

#[test]
fn actions_without_finished_forget_nothing() {
    let mut r = RequestPipelines::default();
    r.on_run("vis", &[accepted("s-r1")]);
    r.forget_finished(&[log("s-r1"), command("s-r1")]);
    assert_eq!(r.pipeline_of("s-r1"), Some("vis"));
}

#[test]
fn several_finished_in_one_batch_are_all_forgotten() {
    let mut r = RequestPipelines::default();
    for id in ["s-r1", "s-r2", "s-r3"] {
        r.on_run("vis", &[accepted(id)]);
    }
    r.forget_finished(&[finished("s-r1"), log("s-r2"), finished("s-r3")]);
    assert_eq!(r.pipeline_of("s-r1"), None);
    assert_eq!(r.pipeline_of("s-r2"), Some("vis"));
    assert_eq!(r.pipeline_of("s-r3"), None);
}
