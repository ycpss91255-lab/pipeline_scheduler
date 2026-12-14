use ros_env::builtin_interfaces::msg::Time;
use ros_env::diagnostic_msgs::msg::KeyValue;
use ros_env::pipeline_scheduler_msgs::msg::{StepCommand, StepStatus, Wiring, WiringEntry};

fn main() {
    let cmd = StepCommand {
        request_id: "r-000042".to_string(),
        step: "seg_a".to_string(),
        mode: StepCommand::ONCE,
        params: vec![KeyValue {
            key: "storage_level".to_string(),
            value: "2".to_string(),
        }],
        timeout_ms: 1500,
        ..Default::default()
    };

    let mut wiring = Wiring::default();
    wiring.entries.push(WiringEntry {
        step: "seg_a".to_string(),
        port: "frame".to_string(),
        topic: "/vision/vision_v1/src/frame".to_string(),
    });

    let status = StepStatus {
        request_id: cmd.request_id.clone(),
        step: cmd.step.clone(),
        state: StepStatus::FAILED,
        detail: "input 'image' has no message".to_string(),
        duration_ms: 12,
        stamp: Time {
            sec: 1_796_745_600,
            ..Default::default()
        },
    };

    let p = &cmd.params[0];
    let e = &wiring.entries[0];
    println!(
        "cmd={}/{}/{}/{}ms param={}={} entry={}.{}->{} status={}/{}/{}ms/{}",
        cmd.request_id,
        cmd.step,
        cmd.mode,
        cmd.timeout_ms,
        p.key,
        p.value,
        e.step,
        e.port,
        e.topic,
        status.state,
        status.detail,
        status.duration_ms,
        status.stamp.sec
    );
}
