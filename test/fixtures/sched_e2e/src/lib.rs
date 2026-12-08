//! A fake module node made with the integration package: input port `in`,
//! output port `out` (G8: the names differ). Their layers 1–3 topics come
//! from the parameters `topics.input.in` / `topics.output.out`; the
//! scheduler's Wiring announcement moves them.
//!
//! Data and commands travel on different topics, so a command may arrive
//! before the input it needs. Each input message serves one command, in
//! order: a command takes the unused message if there is one, otherwise it
//! waits up to [`INPUT_WAIT`] for the next. (std_msgs/String carries no
//! request id, so pairing is by order; the test runs one request at a time.)
//! On a ONCE command with its input the node turns it into an output with
//! `transform(data, params)`, publishes it, prints
//! `<name>: <request_id> params=<k=v,...> in=<data> out=<output>` on stdout
//! and reports DONE; with no input within [`INPUT_WAIT`] it reports FAILED
//! `input 'in' has no message`.

use std::collections::VecDeque;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pipeline_scheduler_step::ros::{StepNode, StepRequest};
use rclrs::*;
use ros_env::std_msgs::msg::String as StringMsg;

pub type Transform = fn(&str, &[(String, String)]) -> String;

/// How long a command waits for its input before it reports FAILED.
pub const INPUT_WAIT: Duration = Duration::from_secs(5);
/// How often waiting commands are checked against [`INPUT_WAIT`].
const WAIT_CHECK: Duration = Duration::from_millis(100);
const NO_INPUT: &str = "input 'in' has no message";

/// Input messages not used yet, or commands waiting for one (never both).
#[derive(Default)]
struct Queue {
    unused: Option<String>,
    waiting: VecDeque<(StepRequest, Instant)>,
}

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
    let queue: Arc<Mutex<Queue>> = Arc::default();
    let process = {
        let name = name.to_string();
        Arc::new(move |req: StepRequest, data: String| {
            let out = transform(&data, req.params());
            let params: Vec<String> = req.params().iter().map(|(k, v)| format!("{k}={v}")).collect();
            println!("{name}: {} params={} in={data} out={out}", req.request_id(), params.join(","));
            match publisher.publish(StringMsg { data: out }) {
                Ok(()) => req.done(),
                Err(e) => req.failed(&format!("output 'out': publish failed: {e}")),
            }
        })
    };
    {
        let (queue, process) = (Arc::clone(&queue), Arc::clone(&process));
        step.input::<StringMsg, _>("in", &input.get(), data_qos(), move |msg: StringMsg| {
            let mut q = queue.lock().unwrap();
            match q.waiting.pop_front() {
                Some((req, _)) => process(req, msg.data),
                None => q.unused = Some(msg.data),
            }
        })?;
    }
    {
        let queue = Arc::clone(&queue);
        step.on_command(move |req: StepRequest| {
            let mut q = queue.lock().unwrap();
            match q.unused.take() {
                Some(data) => process(req, data),
                None => q.waiting.push_back((req, Instant::now() + INPUT_WAIT)),
            }
        });
    }
    let _wait_check = node.create_timer_repeating(WAIT_CHECK, move || {
        let mut q = queue.lock().unwrap();
        let now = Instant::now();
        while q.waiting.front().is_some_and(|(_, until)| *until <= now) {
            if let Some((req, _)) = q.waiting.pop_front() {
                req.failed(NO_INPUT);
            }
        }
    })?;

    executor.spin(SpinOptions::default()).first_error()?;
    Ok(())
}
