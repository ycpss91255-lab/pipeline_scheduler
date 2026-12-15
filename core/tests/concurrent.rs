mod common;

use common::*;
use pipeline_scheduler_core::{Outcome, Scheduler, StepState};

#[test]
fn interleaved_requests_do_not_interfere() {
    let mut h = Harness::new(chain_pipeline())
        .script_for("s-r1", "a", Some(100))
        .script_for("s-r1", "b", Some(10))
        .script_for("s-r2", "a", Some(10))
        .script_for("s-r2", "b", Some(10));
    h.send(run(&[], 0));
    h.advance_to(5);
    h.send(run(&[], 0));

    h.advance_to(50);
    assert_eq!(
        h.commands("s-r1"),
        vec!["a"],
        "s-r2 progress must not advance s-r1"
    );
    assert_eq!(h.commands("s-r2"), vec!["a", "b"]);
    assert_eq!(h.finished("s-r2"), vec![Outcome::Completed]);
    assert!(h.finished("s-r1").is_empty());

    h.advance_to(1000);
    assert_eq!(
        h.log("s-r1"),
        vec![
            rec("s-r1", "a", StepState::Started, 0),
            rec("s-r1", "a", StepState::Done, 100),
            rec("s-r1", "b", StepState::Started, 0),
            rec("s-r1", "b", StepState::Done, 10),
        ]
    );
    assert_eq!(
        h.log("s-r2"),
        vec![
            rec("s-r2", "a", StepState::Started, 0),
            rec("s-r2", "a", StepState::Done, 10),
            rec("s-r2", "b", StepState::Started, 0),
            rec("s-r2", "b", StepState::Done, 10),
        ]
    );
    assert_eq!(h.finished("s-r1"), vec![Outcome::Completed]);
}

#[test]
fn deadlines_are_per_request() {
    let mut h = Harness::new(chain_pipeline())
        .script_for("s-r1", "a", Some(10))
        .script_for("s-r1", "b", None)
        .script_for("s-r2", "a", Some(10))
        .script_for("s-r2", "b", Some(10));
    h.send(run(&[], 100));
    h.send(run(&[], 0));
    h.advance_to(1000);
    assert_eq!(h.finished("s-r1"), vec![Outcome::TimedOut]);
    assert_eq!(h.finished("s-r2"), vec![Outcome::Completed]);
    assert!(h.log("s-r2").iter().all(|r| r.state != StepState::Timeout));
}

#[test]
fn request_ids_are_created_by_the_scheduler_and_never_reused() {
    let mut s = scheduler(chain_pipeline());
    let mut seen = std::collections::BTreeSet::new();
    for t in 0..5u64 {
        let id = accepted_id(&s.handle(run(&[], 0), t * 100));
        assert!(!id.is_empty());
        assert!(seen.insert(id.clone()), "id {id} handed out twice");
        s.handle(status(&id, "a", StepState::Done), t * 100 + 1);
        let out = s.handle(status(&id, "b", StepState::Done), t * 100 + 2);
        assert_eq!(finished_in(&out, &id), vec![Outcome::Completed]);
    }
}

#[test]
fn request_ids_are_predictable() {
    let mut s = scheduler(chain_pipeline());
    assert_eq!(accepted_id(&s.handle(run(&[], 0), 0)), "s-r1");
    assert_eq!(accepted_id(&s.handle(run(&[], 0), 0)), "s-r2");
}

#[test]
fn commands_and_logs_carry_the_created_id() {
    let mut h = Harness::new(chain_pipeline())
        .script("a", Some(10))
        .script("b", Some(10));
    let id = accepted_id(&h.send(run(&[], 0)));
    h.advance_to(1000);
    assert_eq!(h.commands(&id), vec!["a", "b"]);
    assert_eq!(h.log(&id).len(), 4);
    assert_eq!(h.finished(&id), vec![Outcome::Completed]);
}

#[test]
fn request_ids_are_unique_within_and_across_sessions() {
    let mut seen = std::collections::BTreeSet::new();
    for session in ["first", "second"] {
        let mut s = Scheduler::new(vec![chain_pipeline()], session).expect("valid pipeline");
        for t in 0..2 {
            let id = accepted_id(&s.handle(run(&[], 0), t));
            assert!(seen.insert(id.clone()), "session {session} reused {id}");
        }
    }
}
