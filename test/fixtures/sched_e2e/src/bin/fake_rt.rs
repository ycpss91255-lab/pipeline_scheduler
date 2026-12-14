use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use pipeline_scheduler_step::ros::{ContinuousStart, StepNode, StepRequest};
use rclrs::*;
use ros_env::std_msgs::msg::String as StringMsg;

const PERIOD: Duration = Duration::from_millis(100);

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("fake_rt: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let context = Context::default_from_env()?;
    let mut executor = context.create_basic_executor();
    let node = executor.create_node("fake_rt")?;
    let output = node
        .declare_parameter::<Arc<str>>("topics.output.out")
        .mandatory()
        .map_err(|e| format!("parameter 'topics.output.out': {e}"))?;

    let step = StepNode::new(&node)?;
    let qos = QOS_PROFILE_DEFAULT.reliable().volatile().keep_last(10);
    let publisher = Arc::new(step.output::<StringMsg>("out", &output.get(), qos)?);
    let running = Arc::new(AtomicBool::new(false));
    let count = Arc::new(AtomicU64::new(0));

    let (on, off) = (Arc::clone(&running), Arc::clone(&running));
    step.on_continuous(
        move |start: ContinuousStart| {
            println!("fake_rt: continuous {}", start.request_id);
            if on.swap(true, Ordering::SeqCst) {
                return;
            }
            let (running, count, publisher) =
                (Arc::clone(&on), Arc::clone(&count), Arc::clone(&publisher));
            std::thread::spawn(move || {
                while running.load(Ordering::SeqCst) {
                    let n = count.fetch_add(1, Ordering::SeqCst) + 1;
                    let _ = publisher.publish(StringMsg {
                        data: format!("rt-{n}"),
                    });
                    std::thread::sleep(PERIOD);
                }
            });
        },
        move |request_id: &str| {
            println!("fake_rt: stop {request_id}");
            off.store(false, Ordering::SeqCst);
        },
    );
    step.on_command(|req: StepRequest| {
        println!("fake_rt: once {}", req.request_id());
        req.failed("fake_rt runs only continuously");
    });

    executor.spin(SpinOptions::default()).first_error()?;
    Ok(())
}
