//! The example node with the integration package: the lines marked `+`
//! are what it adds. Ports `in` / `out` (G8: input and output names differ).
//! - ONCE: process the latest input, publish, report DONE; without an
//!   input report FAILED. Input "drop": drop the request (test hook).
//! - CONTINUOUS: process every input as it arrives until stopped.
//! Its ports go through the package, so a Wiring announcement rewires them.

use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use e2e_nodes::{data_qos, process, string_param, PREFIX_PARAM};
use pipeline_scheduler_step::ros::{ContinuousStart, StepNode, StepRequest}; // +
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
    let input = string_param(&node, "topics.input.in")?;
    let output = string_param(&node, "topics.output.out")?;
    let prefix: Arc<str> = string_param(&node, PREFIX_PARAM)?.get();

    // + Reads scheduler.step / scheduler.node / scheduler.wiring.enabled,
    // + subscribes the scheduler's step_command and wiring topics.
    let step = StepNode::new(&node)?;

    // + Ports via the package (port name, layers 1–3 topic, QoS).
    let publisher = Arc::new(step.output::<StringMsg>("out", &output.get(), data_qos())?);

    let latest: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    // Request id of the running CONTINUOUS mode, if any.
    let continuous: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    {
        let latest = Arc::clone(&latest);
        let continuous = Arc::clone(&continuous);
        let publisher = Arc::clone(&publisher);
        let prefix = Arc::clone(&prefix);
        step.input::<StringMsg, _>("in", &input.get(), data_qos(), move |msg: StringMsg| {
            if continuous.lock().unwrap().is_some() {
                let _ = publisher.publish(StringMsg {
                    data: process(&prefix, &msg.data),
                });
            } else {
                *latest.lock().unwrap() = Some(msg.data);
            }
        })?;
    }

    // + ONCE: STARTED is sent by the package; the node reports the end.
    {
        let publisher = Arc::clone(&publisher);
        let prefix = Arc::clone(&prefix);
        step.on_command(move |req: StepRequest| {
            let Some(data) = latest.lock().unwrap().take() else {
                req.failed("input 'in' has no message");
                return;
            };
            if data == "drop" {
                drop(req);
                return;
            }
            match publisher.publish(StringMsg {
                data: process(&prefix, &data),
            }) {
                Ok(()) => req.done(),
                Err(e) => req.failed(&format!("output 'out': publish failed: {e}")),
            }
        });
    }

    // + CONTINUOUS: start / stop hooks. The package sends STARTED before
    // + `start`, and DONE after `stop` (on STOP, or before a new CONTINUOUS
    // + replaces this one: stop(old), then start(new)).
    {
        let on_start = Arc::clone(&continuous);
        let on_stop = Arc::clone(&continuous);
        step.on_continuous(
            move |run: ContinuousStart| {
                *on_start.lock().unwrap() = Some(run.request_id);
            },
            move |request_id: &str| {
                let mut c = on_stop.lock().unwrap();
                if c.as_deref() == Some(request_id) {
                    *c = None;
                }
            },
        );
    }

    executor.spin(SpinOptions::default()).first_error()?;
    Ok(())
}
