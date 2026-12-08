//! `Scheduler::next_deadline`: earliest absolute deadline among requests in
//! flight, so the outer layer knows when to send the next Tick.
mod common;

use common::*;
use pipeline_scheduler_core::{Event, StepState};

#[test]
fn none_when_idle() {
    let s = scheduler(chain_pipeline());
    assert_eq!(s.next_deadline(), None);
}

#[test]
fn none_when_no_request_has_a_deadline() {
    let mut s = scheduler(chain_pipeline());
    s.handle(run("r1", &[], None), 0);
    assert_eq!(s.next_deadline(), None);
}

#[test]
fn earliest_absolute_deadline_among_requests() {
    let mut s = scheduler(chain_pipeline());
    s.handle(run("r1", &[], Some(1000)), 100);
    assert_eq!(s.next_deadline(), Some(1100));
    s.handle(run("r2", &[], Some(500)), 200);
    assert_eq!(s.next_deadline(), Some(700));
    s.handle(run("r3", &[], None), 300);
    assert_eq!(s.next_deadline(), Some(700));
}

#[test]
fn rejected_request_does_not_count() {
    let mut s = scheduler(chain_pipeline());
    s.handle(run("r1", &[], Some(1000)), 0);
    s.handle(run("r1", &[], Some(10)), 0); // duplicate -> rejected
    s.handle(run("r2", &["nope"], Some(10)), 0); // unknown output -> rejected
    assert_eq!(s.next_deadline(), Some(1000));
}

#[test]
fn updated_when_requests_finish() {
    let mut s = scheduler(chain_pipeline());
    s.handle(run("r1", &[], Some(1000)), 0);
    s.handle(run("r2", &[], Some(500)), 0);
    s.handle(run("r3", &[], Some(800)), 0);
    s.handle(run("r4", &[], None), 0);

    // r2 completes
    s.handle(status("r2", "a", StepState::Done), 10);
    s.handle(status("r2", "b", StepState::Done), 20);
    assert_eq!(s.next_deadline(), Some(800));

    // r3 fails
    s.handle(failed("r3", "a", "boom"), 30);
    assert_eq!(s.next_deadline(), Some(1000));

    // r1 times out; only r4 (no deadline) is left
    s.handle(Event::Tick, 1000);
    assert_eq!(s.next_deadline(), None);
}
