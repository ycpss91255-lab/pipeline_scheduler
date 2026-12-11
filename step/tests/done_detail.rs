use std::time::Duration;

use pipeline_scheduler_step::command::{Command, Dispatcher, Outcome};
use pipeline_scheduler_step::status::{State, Status, StepRun};

const T0: Duration = Duration::from_secs(1_796_745_600);

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn once(request_id: &str) -> Command {
    Command {
        request_id: request_id.to_string(),
        step: "seg_a".to_string(),
        mode: 1,
        params: vec![],
        timeout_ms: 1000,
        skipped_inputs: vec![],
    }
}

#[test]
fn run_done_with_carries_the_detail() {
    let (run, _) = StepRun::start("r-1", "seg_a", T0);
    let s = run.done_with(T0 + ms(40), "skipped: x");
    assert_eq!(
        s,
        Status {
            request_id: "r-1".to_string(),
            step: "seg_a".to_string(),
            state: State::Done,
            detail: "skipped: x".to_string(),
            duration_ms: 40,
            stamp: T0 + ms(40),
        }
    );
}

#[test]
fn run_done_with_empty_detail_equals_done() {
    let (run, _) = StepRun::start("r-1", "seg_a", T0);
    assert_eq!(run.done_with(T0 + ms(7), ""), run.done(T0 + ms(7)));
    assert_eq!(run.done_with(T0 + ms(7), "").detail, "");
}

#[test]
fn finish_done_with_reports_done_with_the_detail() {
    let mut d = Dispatcher::new("seg_a");
    d.on_command(once("r-1"), T0);
    let s = d
        .finish("r-1", Outcome::DoneWith("skipped: x".into()), T0 + ms(25))
        .expect("r-1 is running");
    assert_eq!(s.state, State::Done);
    assert_eq!(s.detail, "skipped: x");
    assert_eq!(s.duration_ms, 25);
    assert!(d.once_requests().is_empty(), "the request is finished");
}

#[test]
fn finish_done_with_empty_detail_equals_done() {
    let mut a = Dispatcher::new("seg_a");
    let mut b = Dispatcher::new("seg_a");
    a.on_command(once("r-1"), T0);
    b.on_command(once("r-1"), T0);
    assert_eq!(
        a.finish("r-1", Outcome::DoneWith(String::new()), T0 + ms(3)),
        b.finish("r-1", Outcome::Done, T0 + ms(3)),
    );
}
