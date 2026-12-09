//! StepNode read-only accessors (decision on #2, v0.1.2; ROS layer, run by
//! `just test-ros`). StepNode declares and reads the `scheduler.*`
//! parameters, so the node cannot declare them a second time; it reads the
//! values through `step()`, `scheduler_node()`, `wiring_enabled()` and
//! `input_buffer()` instead. The values are the ones the package uses, and
//! the node needs neither its own declaration nor undeclared parameters.

use pipeline_scheduler_step::ros::StepNode;
use rclrs::{Context, CreateBasicExecutor, Executor, InitOptions, Node};

/// A node with the given `-p` parameters (no communication needed). The
/// node does not declare anything itself and does not allow undeclared
/// parameters.
fn node_with(name: &str, params: &[&str]) -> (Executor, Node) {
    let mut args = vec!["accessors".to_string(), "--ros-args".to_string()];
    for p in params {
        args.push("-p".to_string());
        args.push(p.to_string());
    }
    let context = Context::new(args, InitOptions::new()).expect("context");
    let executor = context.create_basic_executor();
    let node = executor.create_node(name).expect("node");
    (executor, node)
}

#[test]
fn accessors_return_the_parameters_read() {
    let (_ex, node) = node_with(
        "accessors_a",
        &[
            "scheduler.step:=seg_a",
            "scheduler.node:=/t/pipeline_scheduler",
            "scheduler.wiring.enabled:=true",
            "scheduler.input_buffer:=8",
        ],
    );
    let step = StepNode::new(&node).expect("StepNode");
    assert_eq!(step.step(), "seg_a");
    assert_eq!(step.scheduler_node(), "/t/pipeline_scheduler");
    assert!(step.wiring_enabled());
    assert_eq!(step.input_buffer(), 8usize);
}

#[test]
fn accessors_follow_other_values() {
    let (_ex, node) = node_with(
        "accessors_b",
        &[
            "scheduler.step:=cmp",
            "scheduler.node:=/other/sched",
            "scheduler.wiring.enabled:=false",
            "scheduler.input_buffer:=3",
        ],
    );
    let step = StepNode::new(&node).expect("StepNode");
    assert_eq!(step.step(), "cmp");
    assert_eq!(step.scheduler_node(), "/other/sched");
    assert!(!step.wiring_enabled());
    assert_eq!(step.input_buffer(), 3usize);
}
