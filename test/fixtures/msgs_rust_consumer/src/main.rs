// ROS test environment check (issue #2, 第二刀): the Rust bindings that
// rosidl_generator_rs generates for pipeline_scheduler_msgs compile and
// expose the fields the integration package needs (StepCommand.params,
// WiringEntry.step, StepStatus.stamp, StepCommand.timeout_ms).
use ros_env::diagnostic_msgs::msg::KeyValue;
use ros_env::pipeline_scheduler_msgs::msg::{StepCommand, StepStatus, Wiring, WiringEntry};

fn main() {
    let mut cmd = StepCommand::default();
    cmd.request_id = "r-000042".to_string();
    cmd.step = "seg_a".to_string();
    cmd.mode = StepCommand::ONCE;
    cmd.timeout_ms = 1500;
    cmd.params.push(KeyValue {
        key: "storage_level".to_string(),
        value: "2".to_string(),
    });

    let mut wiring = Wiring::default();
    wiring.entries.push(WiringEntry {
        step: "seg_a".to_string(),
        port: "frame".to_string(),
        topic: "/vision/vision_v1/src/frame".to_string(),
    });

    let mut status = StepStatus::default();
    status.request_id = cmd.request_id.clone();
    status.step = cmd.step.clone();
    status.state = StepStatus::FAILED;
    status.detail = "input 'image' has no message".to_string();
    status.duration_ms = 12;
    status.stamp.sec = 1_796_745_600;

    let p = &cmd.params[0];
    let e = &wiring.entries[0];
    println!(
        "cmd={}/{}/{}/{}ms param={}={} entry={}.{}->{} status={}/{}/{}ms/{}",
        cmd.request_id, cmd.step, cmd.mode, cmd.timeout_ms, p.key, p.value,
        e.step, e.port, e.topic,
        status.state, status.detail, status.duration_ms, status.stamp.sec
    );
}
