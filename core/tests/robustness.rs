//! Statuses for unknown requests or steps are ignored, never panic.
mod common;

use common::*;
use pipeline_scheduler_core::{Outcome, Scheduler, StepState};

#[test]
fn status_for_unknown_request_is_ignored() {
    let mut s = Scheduler::new(chain_pipeline());
    for state in [StepState::Started, StepState::Done, StepState::Failed] {
        let out = s.handle(status("nobody", "a", state), 0);
        assert!(out.is_empty(), "{out:?}");
    }
}

#[test]
fn status_for_unknown_step_is_ignored() {
    let mut h = Harness::new(chain_pipeline()).script("a", Some(10)).script("b", Some(10));
    h.send(run("r1", &[], None));
    let out = h.send(status("r1", "ghost", StepState::Done));
    assert!(out.is_empty(), "{out:?}");
    // the request keeps going normally
    h.advance_to(1000);
    assert_eq!(h.commands("r1"), vec!["a", "b"]);
    assert_eq!(h.finished("r1"), vec![Outcome::Completed]);
}

#[test]
fn status_after_completion_is_ignored() {
    let mut h = Harness::new(chain_pipeline()).script("a", Some(10)).script("b", Some(10));
    h.send(run("r1", &[], None));
    h.advance_to(100);
    assert_eq!(h.finished("r1"), vec![Outcome::Completed]);
    let out = h.send(status("r1", "b", StepState::Done));
    assert!(out.is_empty(), "{out:?}");
}

#[test]
fn tick_with_nothing_running_is_harmless() {
    let mut s = Scheduler::new(chain_pipeline());
    assert!(s.handle(pipeline_scheduler_core::Event::Tick, 0).is_empty());
    assert!(s.handle(pipeline_scheduler_core::Event::Tick, u64::MAX).is_empty());
}
