use pipeline_scheduler_step::ros::StepNode;
use rclrs::{
    Context, CreateBasicExecutor, Executor, InitOptions, IntoNodeOptions, Node, QOS_PROFILE_DEFAULT,
};
use ros_env::std_msgs::msg::String as StringMsg;
use std::sync::OnceLock;

const PARAMS: [&str; 4] = [
    "scheduler.step:=seg_a",
    "scheduler.node:=/t/pipeline_scheduler",
    "scheduler.wiring.enabled:=true",
    "scheduler.input_buffer:=8",
];

fn shared_context() -> &'static Context {
    static CONTEXT: OnceLock<Context> = OnceLock::new();
    CONTEXT.get_or_init(|| {
        Context::new(["ros_ports".to_string()], InitOptions::new()).expect("context")
    })
}

fn node_with(name: &str, params: &[&str]) -> (Executor, Node) {
    let mut args = vec!["--ros-args".to_string()];
    for p in params {
        args.push("-p".to_string());
        args.push(p.to_string());
    }
    let executor = shared_context().create_basic_executor();
    let node = executor.create_node(name.arguments(args)).expect("node");
    (executor, node)
}

fn node(name: &str) -> (Executor, Node) {
    node_with(name, &PARAMS)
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
    assert!(
        err.to_string().contains("frame"),
        "error names the port: {err}"
    );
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
    assert!(
        err.to_string().contains("mask"),
        "error names the port: {err}"
    );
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
    assert!(
        err.to_string().contains("depth"),
        "error names the port: {err}"
    );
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
    assert!(
        err.to_string().contains("geometry"),
        "error names the port: {err}"
    );
}

fn rid(m: &StringMsg) -> String {
    m.data
        .split_once('|')
        .map(|(r, _)| r.to_string())
        .unwrap_or_default()
}

#[test]
fn input_buffer_parameter_is_mandatory() {
    let (_ex, node) = node_with("no_buffer", &PARAMS[..3]);
    let err = StepNode::new(&node)
        .err()
        .expect("missing scheduler.input_buffer must be rejected");
    assert!(
        err.to_string().contains("scheduler.input_buffer"),
        "error names it: {err}"
    );
}

#[test]
fn input_buffer_zero_is_an_error() {
    let mut params = PARAMS;
    params[3] = "scheduler.input_buffer:=0";
    let (_ex, node) = node_with("zero_buffer", &params);
    let err = StepNode::new(&node)
        .err()
        .expect("scheduler.input_buffer 0 must be rejected");
    assert!(
        err.to_string().contains("scheduler.input_buffer"),
        "error names it: {err}"
    );
}

#[test]
fn paired_and_latest_inputs_register() {
    let (_ex, node) = node("pairing_ports");
    let step = StepNode::new(&node).expect("StepNode");
    step.paired_input::<StringMsg, _, _>(
        "image",
        "/t/f/image",
        QOS_PROFILE_DEFAULT,
        rid,
        |_m: StringMsg| {},
    )
    .expect("paired input 'image'");
    step.latest_input::<StringMsg, _>(
        "prompt",
        "/t/f/prompt",
        QOS_PROFILE_DEFAULT,
        |_m: StringMsg| {},
    )
    .expect("latest input 'prompt'");
    let _out = step
        .output::<StringMsg>("mask", "/t/f/mask", QOS_PROFILE_DEFAULT)
        .expect("output 'mask'");
}

#[test]
fn port_names_stay_unique_across_input_kinds() {
    let (_ex, node) = node("pairing_dup");
    let step = StepNode::new(&node).expect("StepNode");
    step.paired_input::<StringMsg, _, _>(
        "image",
        "/t/g/image",
        QOS_PROFILE_DEFAULT,
        rid,
        |_m: StringMsg| {},
    )
    .expect("first registration");
    let err = step
        .latest_input::<StringMsg, _>(
            "image",
            "/t/g/image2",
            QOS_PROFILE_DEFAULT,
            |_m: StringMsg| {},
        )
        .err()
        .expect("latest input 'image' after paired input 'image' must be rejected");
    assert!(
        err.to_string().contains("image"),
        "error names the port: {err}"
    );
    let _out = step
        .output::<StringMsg>("prompt", "/t/g/out", QOS_PROFILE_DEFAULT)
        .expect("output 'prompt'");
    let err = step
        .latest_input::<StringMsg, _>(
            "prompt",
            "/t/g/prompt",
            QOS_PROFILE_DEFAULT,
            |_m: StringMsg| {},
        )
        .err()
        .expect("latest input 'prompt' after output 'prompt' must be rejected");
    assert!(
        err.to_string().contains("prompt"),
        "error names the port: {err}"
    );
}

#[test]
fn nodes_built_on_many_threads_at_once_do_not_crash_the_process() {
    let workers: Vec<_> = (0..16)
        .map(|t| {
            std::thread::spawn(move || {
                for i in 0..60 {
                    let (_ex, node) = node(&format!("concurrent_{t}_{i}"));
                    let step = StepNode::new(&node).expect("StepNode");
                    step.input::<StringMsg, _>(
                        "in",
                        "/t/h/in",
                        QOS_PROFILE_DEFAULT,
                        |_m: StringMsg| {},
                    )
                    .expect("input 'in'");
                    let _out = step
                        .output::<StringMsg>("out", "/t/h/out", QOS_PROFILE_DEFAULT)
                        .expect("output 'out'");
                }
            })
        })
        .collect();
    for worker in workers {
        worker.join().expect("worker thread");
    }
}
