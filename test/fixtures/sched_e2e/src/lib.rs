use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use pipeline_scheduler_step::ros::{StepNode, StepRequest};
use rclrs::*;
use ros_env::std_msgs::msg::String as StringMsg;

pub type Transform = fn(&str, &[(String, String)]) -> String;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    Paired,
    Latest,
}

pub const DELAY_PARAM: &str = "delay_out_ms";

pub const DETAIL_PARAM: &str = "done_detail";

pub fn request_id_of(data: &str) -> String {
    data.split_once('|')
        .map(|(r, _)| r.to_string())
        .unwrap_or_default()
}

pub fn payload_of(data: &str) -> &str {
    data.split_once('|').map_or(data, |(_, p)| p)
}

pub fn main(name: &str, input: Input, reads_delay: bool, transform: Transform) -> ExitCode {
    match run(name, input, reads_delay, transform) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{name}: {e}");
            ExitCode::FAILURE
        }
    }
}

fn string_param(
    node: &Node,
    name: &str,
) -> Result<MandatoryParameter<Arc<str>>, Box<dyn std::error::Error>> {
    node.declare_parameter::<Arc<str>>(name)
        .mandatory()
        .map_err(|e| format!("parameter '{name}': {e}").into())
}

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
        Input::Latest => step.latest_input::<StringMsg, _>(
            "in",
            &input_topic.get(),
            data_qos(),
            |_m: StringMsg| {},
        )?,
    }

    let name = name.to_string();
    step.on_command(move |req: StepRequest| {
        let Some(msg) = req.input::<StringMsg>("in") else {
            req.failed("input 'in' missing although the package paired it");
            return;
        };
        let data = payload_of(&msg.data).to_string();
        let out = transform(&data, req.params());
        let params: Vec<String> = req
            .params()
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        println!(
            "{name}: {} params={} in={data} out={out}",
            req.request_id(),
            params.join(",")
        );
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
        let msg = StringMsg {
            data: format!("{}|{out}", req.request_id()),
        };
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
