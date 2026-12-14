use std::process::ExitCode;
use std::sync::Arc;

use e2e_nodes::{data_qos, payload_of, request_id_of, string_param};
use pipeline_scheduler_step::ros::{StepNode, StepRequest};
use rclrs::*;
use ros_env::std_msgs::msg::String as StringMsg;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("join_step_node: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let context = Context::default_from_env()?;
    let mut executor = context.create_basic_executor();
    let node = executor.create_node("join_step_node")?;
    let input_a = string_param(&node, "topics.input.a")?;
    let input_b = string_param(&node, "topics.input.b")?;
    let output = string_param(&node, "topics.output.out")?;

    let step = StepNode::new(&node)?;
    let publisher = Arc::new(step.output::<StringMsg>("out", &output.get(), data_qos())?);
    for (port, topic) in [("a", input_a.get()), ("b", input_b.get())] {
        step.paired_input::<StringMsg, _, _>(
            port,
            &topic,
            data_qos(),
            |msg: &StringMsg| request_id_of(&msg.data),
            |_msg: StringMsg| {},
        )?;
    }

    step.on_command(move |req: StepRequest| {
        let show = |port: &str| {
            req.input::<StringMsg>(port)
                .map_or_else(|| "none".to_string(), |m| payload_of(&m.data).to_string())
        };
        let data = format!("a={} b={}", show("a"), show("b"));
        match publisher.publish(StringMsg { data }) {
            Ok(()) => req.done(),
            Err(e) => req.failed(&format!("output 'out': publish failed: {e}")),
        }
    });

    executor.spin(SpinOptions::default()).first_error()?;
    Ok(())
}
