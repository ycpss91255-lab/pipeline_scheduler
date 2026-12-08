//! A fake module node made with the integration package: input port `in`,
//! output port `out` (G8: the names differ). Their layers 1–3 topics come
//! from the parameters `topics.input.in` / `topics.output.out`; the
//! scheduler's Wiring announcement moves them.
//!
//! Data and commands travel on different topics, so a command may arrive
//! before the input it needs. The integration package pairs them: data
//! between steps is the string `<request_id>|<payload>` and the node gives
//! the package the function that reads the request id ([`Input::Paired`]);
//! an external input carries no request id and the newest message is used
//! ([`Input::Latest`]). The package calls the command handler once the
//! input is there, or reports FAILED when `StepCommand.timeout_ms` passes
//! first.
//!
//! On a ONCE command the node turns the input payload into an output with
//! `transform(payload, params)`, prints
//! `<name>: <request_id> params=<k=v,...> in=<payload> out=<output>` on
//! stdout, reports DONE and publishes `<request_id>|<output>`. A fake whose
//! module.toml declares the request parameter `delay_out_ms` (fake_a only;
//! a module reads only the keys it declares) publishes `n` ms after DONE
//! when the request carries `delay_out_ms=<n>`, so the next step's command
//! arrives before its input. Such a fake also reads the request parameter
//! `done_detail`: with `done_detail=<text>` it reports DONE with that
//! detail (`StepRequest::done_with`, some items skipped).

use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use pipeline_scheduler_step::ros::{StepNode, StepRequest};
use rclrs::*;
use ros_env::std_msgs::msg::String as StringMsg;

pub type Transform = fn(&str, &[(String, String)]) -> String;

/// How the fake's input port `in` is registered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    /// From another step: paired by the request id in the data.
    Paired,
    /// External (no request id): the newest message.
    Latest,
}

/// Request parameter: publish the output this many ms after DONE.
pub const DELAY_PARAM: &str = "delay_out_ms";

/// Request parameter: report DONE with this detail.
pub const DETAIL_PARAM: &str = "done_detail";

/// The request id of `<request_id>|<payload>` ("" if there is none).
pub fn request_id_of(data: &str) -> String {
    data.split_once('|').map(|(r, _)| r.to_string()).unwrap_or_default()
}

/// The payload of `<request_id>|<payload>` (all of it if there is no '|').
pub fn payload_of(data: &str) -> &str {
    data.split_once('|').map_or(data, |(_, p)| p)
}

/// Run fake module node `name` until it is stopped.
/// `reads_delay`: the module declares [`DELAY_PARAM`] and [`DETAIL_PARAM`]
/// in `[request_params]`.
pub fn main(name: &str, input: Input, reads_delay: bool, transform: Transform) -> ExitCode {
    match run(name, input, reads_delay, transform) {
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

fn run(
    name: &str,
    input: Input,
    reads_delay: bool,
    transform: Transform,
) -> Result<(), Box<dyn std::error::Error>> {
    let context = Context::default_from_env()?;
    let mut executor = context.create_basic_executor();
    let node = executor.create_node(name)?;
    let input_topic = string_param(&node, "topics.input.in")?;
    let output = string_param(&node, "topics.output.out")?;

    let step = StepNode::new(&node)?;
    let publisher = Arc::new(step.output::<StringMsg>("out", &output.get(), data_qos())?);
    match input {
        Input::Paired => step.paired_input::<StringMsg, _, _>(
            "in",
            &input_topic.get(),
            data_qos(),
            |m: &StringMsg| request_id_of(&m.data),
            |_m: StringMsg| {},
        )?,
        Input::Latest => {
            step.latest_input::<StringMsg, _>("in", &input_topic.get(), data_qos(), |_m: StringMsg| {})?
        }
    }

    let name = name.to_string();
    step.on_command(move |req: StepRequest| {
        let Some(msg) = req.input::<StringMsg>("in") else {
            req.failed("input 'in' missing although the package paired it");
            return;
        };
        let data = payload_of(&msg.data).to_string();
        let out = transform(&data, req.params());
        let params: Vec<String> = req.params().iter().map(|(k, v)| format!("{k}={v}")).collect();
        println!("{name}: {} params={} in={data} out={out}", req.request_id(), params.join(","));
        let delay = req
            .params()
            .iter()
            .filter(|_| reads_delay)
            .find(|(k, _)| k == DELAY_PARAM)
            .and_then(|(_, v)| v.parse::<u64>().ok())
            .unwrap_or(0);
        let detail = req
            .params()
            .iter()
            .filter(|_| reads_delay)
            .find(|(k, _)| k == DETAIL_PARAM)
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        let msg = StringMsg { data: format!("{}|{out}", req.request_id()) };
        if delay == 0 {
            match publisher.publish(msg) {
                Ok(()) => req.done_with(&detail),
                Err(e) => req.failed(&format!("output 'out': publish failed: {e}")),
            }
        } else {
            req.done_with(&detail);
            let publisher = Arc::clone(&publisher);
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(delay));
                let _ = publisher.publish(msg);
            });
        }
    });

    executor.spin(SpinOptions::default()).first_error()?;
    Ok(())
}
