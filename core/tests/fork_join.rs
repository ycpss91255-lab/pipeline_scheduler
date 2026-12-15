mod common;

use common::*;
use pipeline_scheduler_core::{Outcome, StepState};

fn harness() -> Harness {
    Harness::new(fork_pipeline())
        .script("src", Some(10))
        .script("seg_a", Some(10))
        .script("seg_b", Some(50))
        .script("cmp", Some(5))
        .script("depth", Some(5))
}

#[test]
fn src_done_commands_both_branches() {
    let mut h = harness();
    h.send(run(&["2d"], 0));
    assert_eq!(h.commands("s-r1"), vec!["src"]);
    h.advance_to(10);
    let mut cmds = h.commands("s-r1");
    cmds.sort();
    assert_eq!(cmds, vec!["seg_a", "seg_b", "src"]);
}

#[test]
fn join_waits_for_all_predecessors() {
    let mut h = harness();
    h.send(run(&["2d"], 0));
    h.advance_to(30);
    assert!(h
        .log("s-r1")
        .contains(&rec("s-r1", "seg_a", StepState::Done, 10)));
    assert_eq!(h.command_count("s-r1", "cmp"), 0, "cmp must wait for seg_b");
    h.advance_to(59);
    assert_eq!(h.command_count("s-r1", "cmp"), 0);
    h.advance_to(60);
    assert_eq!(h.command_count("s-r1", "cmp"), 1);
}

#[test]
fn join_commands_exactly_once() {
    let mut h = harness();
    h.send(run(&["2d"], 0));
    h.advance_to(60);
    assert_eq!(h.command_count("s-r1", "cmp"), 1);
    h.send(status("s-r1", "seg_b", StepState::Done));
    h.send(status("s-r1", "seg_a", StepState::Done));
    h.advance_to(1000);
    assert_eq!(h.command_count("s-r1", "cmp"), 1);
    assert_eq!(h.finished("s-r1"), vec![Outcome::Completed]);
}
