//! StepNode port registration (ROS layer; needs a sourced ROS install, run
//! by `just test-ros`). G8: port names of one module are unique across
//! inputs and outputs, so a Wiring entry (no direction) names exactly one
//! port. Registering an input and an output with the same name is an
//! error that names the port, whichever comes first; so is registering
//! the same port name twice on one side.

use pipeline_scheduler_step::ros::StepNode;
use rclrs::{Context, CreateBasicExecutor, Executor, InitOptions, Node, QOS_PROFILE_DEFAULT};
use ros_env::std_msgs::msg::String as StringMsg;

/// A node with the three scheduler parameters set (no communication needed).
fn node(name: &str) -> (Executor, Node) {
    let args = [
        "ros_ports",
        "--ros-args",
        "-p",
        "scheduler.step:=seg_a",
        "-p",
        "scheduler.node:=/t/pipeline_scheduler",
        "-p",
        "scheduler.wiring.enabled:=true",
    ]
    .map(String::from);
    let context = Context::new(args, InitOptions::new()).expect("context");
    let executor = context.create_basic_executor();
    let node = executor.create_node(name).expect("node");
    (executor, node)
}

#[test]
fn input_then_output_with_the_same_name_is_an_error() {
    let (_ex, node) = node("same_name_a");
    let step = StepNode::new(&node).expect("StepNode");
    step.input::<StringMsg, _>("frame", "/t/a/in", QOS_PROFILE_DEFAULT, |_m: StringMsg| {})
        .expect("first registration");
    let err = step
        .output::<StringMsg>("frame", "/t/a/out", QOS_PROFILE_DEFAULT)
        .err()
        .expect("output 'frame' after input 'frame' must be rejected");
    assert!(err.to_string().contains("frame"), "error names the port: {err}");
}

#[test]
fn output_then_input_with_the_same_name_is_an_error() {
    let (_ex, node) = node("same_name_b");
    let step = StepNode::new(&node).expect("StepNode");
    let _out = step
        .output::<StringMsg>("mask", "/t/b/out", QOS_PROFILE_DEFAULT)
        .expect("first registration");
    let err = step
        .input::<StringMsg, _>("mask", "/t/b/in", QOS_PROFILE_DEFAULT, |_m: StringMsg| {})
        .err()
        .expect("input 'mask' after output 'mask' must be rejected");
    assert!(err.to_string().contains("mask"), "error names the port: {err}");
}

#[test]
fn distinct_input_and_output_names_register() {
    let (_ex, node) = node("distinct_names");
    let step = StepNode::new(&node).expect("StepNode");
    step.input::<StringMsg, _>("in", "/t/c/in", QOS_PROFILE_DEFAULT, |_m: StringMsg| {})
        .expect("input 'in'");
    let _out = step
        .output::<StringMsg>("out", "/t/c/out", QOS_PROFILE_DEFAULT)
        .expect("output 'out'");
}

#[test]
fn the_same_input_registered_twice_is_an_error() {
    let (_ex, node) = node("dup_input");
    let step = StepNode::new(&node).expect("StepNode");
    step.input::<StringMsg, _>("depth", "/t/d/in", QOS_PROFILE_DEFAULT, |_m: StringMsg| {})
        .expect("first registration");
    let err = step
        .input::<StringMsg, _>("depth", "/t/d/in2", QOS_PROFILE_DEFAULT, |_m: StringMsg| {})
        .err()
        .expect("input 'depth' registered twice must be rejected");
    assert!(err.to_string().contains("depth"), "error names the port: {err}");
}

#[test]
fn the_same_output_registered_twice_is_an_error() {
    let (_ex, node) = node("dup_output");
    let step = StepNode::new(&node).expect("StepNode");
    let _out = step
        .output::<StringMsg>("geometry", "/t/e/out", QOS_PROFILE_DEFAULT)
        .expect("first registration");
    let err = step
        .output::<StringMsg>("geometry", "/t/e/out2", QOS_PROFILE_DEFAULT)
        .err()
        .expect("output 'geometry' registered twice must be rejected");
    assert!(err.to_string().contains("geometry"), "error names the port: {err}");
}
