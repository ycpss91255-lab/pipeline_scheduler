//! Two requests in flight at once are kept apart by request_id.
mod common;

use common::*;
use pipeline_scheduler_core::{Outcome, StepState};

#[test]
fn interleaved_requests_do_not_interfere() {
    let mut h = Harness::new(chain_pipeline())
        .script_for("r1", "a", Some(100))
        .script_for("r1", "b", Some(10))
        .script_for("r2", "a", Some(10))
        .script_for("r2", "b", Some(10));
    h.send(run("r1", &[], None)); // r1: a 0..100, b 100..110
    h.advance_to(5);
    h.send(run("r2", &[], None)); // r2: a 5..15, b 15..25

    h.advance_to(50);
    assert_eq!(h.commands("r1"), vec!["a"], "r2 progress must not advance r1");
    assert_eq!(h.commands("r2"), vec!["a", "b"]);
    assert_eq!(h.finished("r2"), vec![Outcome::Completed]);
    assert!(h.finished("r1").is_empty());

    h.advance_to(1000);
    assert_eq!(
        h.log("r1"),
        vec![
            rec("r1", "a", StepState::Started, 0),
            rec("r1", "a", StepState::Done, 100),
            rec("r1", "b", StepState::Started, 0),
            rec("r1", "b", StepState::Done, 10),
        ]
    );
    assert_eq!(
        h.log("r2"),
        vec![
            rec("r2", "a", StepState::Started, 0),
            rec("r2", "a", StepState::Done, 10),
            rec("r2", "b", StepState::Started, 0),
            rec("r2", "b", StepState::Done, 10),
        ]
    );
    assert_eq!(h.finished("r1"), vec![Outcome::Completed]);
}

#[test]
fn deadlines_are_per_request() {
    let mut h = Harness::new(chain_pipeline())
        .script_for("r1", "a", Some(10))
        .script_for("r1", "b", None)
        .script_for("r2", "a", Some(10))
        .script_for("r2", "b", Some(10));
    h.send(run("r1", &[], Some(100)));
    h.send(run("r2", &[], None));
    h.advance_to(1000);
    assert_eq!(h.finished("r1"), vec![Outcome::TimedOut]);
    assert_eq!(h.finished("r2"), vec![Outcome::Completed]);
    assert!(h.log("r2").iter().all(|r| r.state != StepState::Timeout));
}

#[test]
fn duplicate_request_id_in_flight_is_rejected() {
    use pipeline_scheduler_core::Action;
    let mut h = Harness::new(chain_pipeline()).script("a", Some(10)).script("b", Some(10));
    h.send(run("r1", &[], None));
    h.advance_to(5); // r1 still running a

    let out = h.send(run("r1", &[], None));
    let reasons: Vec<_> = out
        .iter()
        .filter_map(|a| match a {
            Action::Rejected { request_id, reason } if request_id == "r1" => Some(reason.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(reasons.len(), 1, "exactly one rejection: {out:?}");
    assert!(reasons[0].contains("r1"), "reason names the request_id: {}", reasons[0]);
    assert!(
        !out.iter().any(|a| matches!(a, Action::Accepted { .. } | Action::Command { .. } | Action::Log(_))),
        "duplicate must not accept, command or log: {out:?}"
    );

    // the original request is unaffected
    h.advance_to(1000);
    assert_eq!(h.commands("r1"), vec!["a", "b"]);
    assert_eq!(
        h.log("r1"),
        vec![
            rec("r1", "a", StepState::Started, 0),
            rec("r1", "a", StepState::Done, 10),
            rec("r1", "b", StepState::Started, 0),
            rec("r1", "b", StepState::Done, 10),
        ]
    );
    assert_eq!(h.finished("r1"), vec![Outcome::Completed]);
}
