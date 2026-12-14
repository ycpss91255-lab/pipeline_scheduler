use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use e2e_nodes::{data_qos, payload_of, process, request_id_of, string_param, PREFIX_PARAM};
use pipeline_scheduler_step::ros::{ContinuousStart, StepNode, StepRequest};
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

    let step = StepNode::new(&node)?;

    let publisher = Arc::new(step.output::<StringMsg>("out", &output.get(), data_qos())?);

    let continuous: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    {
        let continuous = Arc::clone(&continuous);
        let publisher = Arc::clone(&publisher);
        let prefix = Arc::clone(&prefix);
        step.paired_input::<StringMsg, _, _>(
            "in",
            &input.get(),
            data_qos(),
            |msg: &StringMsg| request_id_of(&msg.data),
            move |msg: StringMsg| {
                if continuous.lock().unwrap().is_some() {
                    let _ = publisher.publish(StringMsg {
                        data: process(&prefix, payload_of(&msg.data)),
                    });
                }
            },
        )?;
    }

    {
        let publisher = Arc::clone(&publisher);
        let prefix = Arc::clone(&prefix);
        step.on_command(move |req: StepRequest| {
            let Some(msg) = req.input::<StringMsg>("in") else {
                req.failed("input 'in' missing although paired");
                return;
            };
            let data = payload_of(&msg.data).to_string();
            if data == "drop" {
                drop(req);
                return;
            }
            let skipped = data
                .strip_prefix("skip:")
                .map(|items| format!("skipped: {items}"));
            match publisher.publish(StringMsg {
                data: process(&prefix, &data),
            }) {
                Ok(()) => match skipped {
                    Some(detail) => req.done_with(&detail),
                    None => req.done(),
                },
                Err(e) => req.failed(&format!("output 'out': publish failed: {e}")),
            }
        });
    }

    {
        let on_start = Arc::clone(&continuous);
        let on_stop = Arc::clone(&continuous);
        step.on_continuous(
            move |run: ContinuousStart| {
                eprintln!("start {}", run.request_id);
                *on_start.lock().unwrap() = Some(run.request_id);
            },
            move |request_id: &str| {
                eprintln!("stop {request_id}");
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
