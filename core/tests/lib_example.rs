use pipeline_scheduler_core::*;

#[test]
fn two_step_pipeline_runs_to_completion() {
    let pipeline = Pipeline::new("vis", 1000)
        .step_with("a", &[], StepOpts::new().accepts(&["level"]))
        .step("b", &["a"])
        .output("out", "b");
    let mut s = Scheduler::new(vec![pipeline], "s").expect("valid pipeline");

    let params = vec![("level".to_string(), "3".to_string())];
    let run = RunRequest {
        pipeline: "vis".into(),
        outputs: vec![],
        deadline_ms: 0,
        params: params.clone(),
    };
    let out = s.handle(Event::Run(run), 0);
    assert_eq!(
        out[0],
        Action::Accepted {
            request_id: "s-r1".into()
        }
    );
    assert!(out.contains(&Action::Command {
        request_id: "s-r1".into(),
        step: "a".into(),
        mode: Mode::Once,
        params,
        timeout_ms: 1000,
        skipped_inputs: vec![],
    }));
    assert_eq!(s.next_deadline(), Some(1000));

    let done = |step: &str| {
        Event::Status(StepStatus {
            request_id: "s-r1".into(),
            step: step.into(),
            state: StepState::Done,
            detail: String::new(),
        })
    };
    s.handle(done("a"), 10);
    let out = s.handle(done("b"), 30);
    assert!(out.contains(&Action::Finished {
        request_id: "s-r1".into(),
        outcome: Outcome::Completed
    }));
    assert_eq!(s.next_deadline(), None);
}
