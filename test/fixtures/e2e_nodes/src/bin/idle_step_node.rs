//! A node with the integration package but no command handler: a ONCE
//! command still gets STARTED, then FAILED "dropped without result".

use std::process::ExitCode;

use pipeline_scheduler_step::ros::StepNode;
use rclrs::*;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("idle_step_node: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let context = Context::default_from_env()?;
    let mut executor = context.create_basic_executor();
    let node = executor.create_node("idle_step_node")?;
    let _step = StepNode::new(&node)?;
    executor.spin(SpinOptions::default()).first_error()?;
    Ok(())
}
