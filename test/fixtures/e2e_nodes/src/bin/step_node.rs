//! The example node with the integration package: the lines marked `+`
//! are all it adds. On a ONCE command it processes the latest input and
//! reports DONE; without an input it reports FAILED. Its ports go through
//! the package, so a Wiring announcement rewires them.

use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use e2e_nodes::{data_qos, process, string_param, PREFIX_PARAM};
use pipeline_scheduler_step::ros::{StepNode, StepRequest}; // +
use rclrs::*;
use ros_env::std_msgs::msg::String as StringMsg;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("step_node: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let context = Context::default_from_env()?;
    let mut executor = context.create_basic_executor();
    let node = executor.create_node("step_node")?;
    let input = string_param(&node, "topics.input.data")?;
    let output = string_param(&node, "topics.output.data")?;
    let prefix = string_param(&node, PREFIX_PARAM)?.get();

    // + Reads scheduler.step / scheduler.node / scheduler.wiring.enabled,
    // + subscribes the scheduler's step_command and wiring topics.
    let step = StepNode::new(&node)?;

    let latest: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let store = Arc::clone(&latest);
    // + Ports via the package (port name, layers 1–3 topic, QoS).
    step.input::<StringMsg, _>("data", &input.get(), data_qos(), move |msg: StringMsg| {
        *store.lock().unwrap() = Some(msg.data);
    })?;
    let publisher = step.output::<StringMsg>("data", &output.get(), data_qos())?;

    // + STARTED is sent by the package; the node reports the end.
    step.on_command(move |req: StepRequest| {
        let Some(data) = latest.lock().unwrap().take() else {
            req.failed("input 'data' has no message");
            return;
        };
        if data == "drop" {
            // Test hook: drop the request without a result; the package
            // reports FAILED "dropped without result".
            drop(req);
            return;
        }
        match publisher.publish(StringMsg {
            data: process(&prefix, &data),
        }) {
            Ok(()) => req.done(),
            Err(e) => req.failed(&format!("output 'data': publish failed: {e}")),
        }
    });

    executor.spin(SpinOptions::default()).first_error()?;
    Ok(())
}
