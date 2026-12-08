//! Fan-out and join (D34, D40): src -> {seg_a, seg_b} -> cmp.
mod common;

use common::*;
use pipeline_scheduler_core::{Outcome, StepState};

fn harness() -> Harness {
    Harness::new(fork_pipeline())
        .script("src", Some(10))
        .script("seg_a", Some(10)) // DONE at 20
        .script("seg_b", Some(50)) // DONE at 60
        .script("cmp", Some(5))
        .script("depth", Some(5))
}

#[test]
fn src_done_commands_both_branches() {
    let mut h = harness();
    h.send(run("r1", &["2d"], None));
    assert_eq!(h.commands("r1"), vec!["src"]);
    h.advance_to(10);
    let mut cmds = h.commands("r1");
    cmds.sort();
    assert_eq!(cmds, vec!["seg_a", "seg_b", "src"]);
}

#[test]
fn join_waits_for_all_predecessors() {
    let mut h = harness();
    h.send(run("r1", &["2d"], None));
    h.advance_to(30); // seg_a DONE at 20, seg_b still running
    assert!(h
        .log("r1")
        .contains(&rec("r1", "seg_a", StepState::Done, 10)));
    assert_eq!(h.command_count("r1", "cmp"), 0, "cmp must wait for seg_b");
    h.advance_to(59);
    assert_eq!(h.command_count("r1", "cmp"), 0);
    h.advance_to(60);
    assert_eq!(h.command_count("r1", "cmp"), 1);
}

#[test]
fn join_commands_exactly_once() {
    let mut h = harness();
    h.send(run("r1", &["2d"], None));
    h.advance_to(60);
    assert_eq!(h.command_count("r1", "cmp"), 1);
    // a duplicate DONE from a predecessor must not re-command the join step
    h.send(status("r1", "seg_b", StepState::Done));
    h.send(status("r1", "seg_a", StepState::Done));
    h.advance_to(1000);
    assert_eq!(h.command_count("r1", "cmp"), 1);
    assert_eq!(h.finished("r1"), vec![Outcome::Completed]);
}
