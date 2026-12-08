//! A fake module node made with the integration package: input port `in`,
//! output port `out` (G8: the names differ). Their layers 1–3 topics come
//! from the parameters `topics.input.in` / `topics.output.out`; the
//! scheduler's Wiring announcement moves them.
//!
//! The input keeps its latest message. On a ONCE command the node turns it
//! into an output with `transform(data, params)`, publishes it, prints
//! `<name>: <request_id> params=<k=v,...> in=<data> out=<output>` on stdout
//! and reports DONE; with no input yet it reports FAILED.

use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use pipeline_scheduler_step::ros::{StepNode, StepRequest};
use rclrs::*;
use ros_env::std_msgs::msg::String as StringMsg;

pub type Transform = fn(&str, &[(String, String)]) -> String;

/// Run fake module node `name` until it is stopped.
pub fn main(name: &str, transform: Transform) -> ExitCode {
    match run(name, transform) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{name}: {e}");
            ExitCode::FAILURE
        }
    }
}

fn string_param(node: &Node, name: &str) -> Result<MandatoryParameter<Arc<str>>, Box<dyn std::error::Error>> {
    node.declare_parameter::<Arc<str>>(name)
        .mandatory()
        .map_err(|e| format!("parameter '{name}': {e}").into())
}

/// Between processing stages: reliable, volatile, keep last 10.
fn data_qos() -> QoSProfile {
    QOS_PROFILE_DEFAULT.reliable().volatile().keep_last(10)
}

fn run(name: &str, transform: Transform) -> Result<(), Box<dyn std::error::Error>> {
    let context = Context::default_from_env()?;
    let mut executor = context.create_basic_executor();
    let node = executor.create_node(name)?;
    let input = string_param(&node, "topics.input.in")?;
    let output = string_param(&node, "topics.output.out")?;

    let step = StepNode::new(&node)?;
    let publisher = Arc::new(step.output::<StringMsg>("out", &output.get(), data_qos())?);
    let latest: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    {
        let latest = Arc::clone(&latest);
        step.input::<StringMsg, _>("in", &input.get(), data_qos(), move |msg: StringMsg| {
            *latest.lock().unwrap() = Some(msg.data);
        })?;
    }
    let name = name.to_string();
    step.on_command(move |req: StepRequest| {
        let Some(data) = latest.lock().unwrap().clone() else {
            req.failed("input 'in' has no message");
            return;
        };
        let out = transform(&data, req.params());
        let params: Vec<String> = req.params().iter().map(|(k, v)| format!("{k}={v}")).collect();
        println!("{name}: {} params={} in={data} out={out}", req.request_id(), params.join(","));
        match publisher.publish(StringMsg { data: out }) {
            Ok(()) => req.done(),
            Err(e) => req.failed(&format!("output 'out': publish failed: {e}")),
        }
    });

    executor.spin(SpinOptions::default()).first_error()?;
    Ok(())
}
