//! The example node as is (no integration package): subscribes
//! `topics.input.data`, publishes `topics.output.data` with the prefix.
//! A Wiring announcement must not change its topics.

use std::process::ExitCode;

use e2e_nodes::{data_qos, process, string_param, PREFIX_PARAM};
use rclrs::*;
use ros_env::std_msgs::msg::String as StringMsg;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("plain_node: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let context = Context::default_from_env()?;
    let mut executor = context.create_basic_executor();
    let node = executor.create_node("plain_node")?;
    let input = string_param(&node, "topics.input.data")?;
    let output = string_param(&node, "topics.output.data")?;
    let prefix = string_param(&node, PREFIX_PARAM)?.get();

    let publisher =
        node.create_publisher::<StringMsg>(output.get().as_ref().qos(data_qos()))?;
    let _sub = node.create_subscription(
        input.get().as_ref().qos(data_qos()),
        move |msg: StringMsg| {
            let _ = publisher.publish(StringMsg {
                data: process(&prefix, &msg.data),
            });
        },
    )?;
    executor.spin(SpinOptions::default()).first_error()?;
    Ok(())
}
