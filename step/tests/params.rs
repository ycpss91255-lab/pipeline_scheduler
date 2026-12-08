//! Parameter names and scheduler endpoint names (issue #2, 第二刀;
//! doc/contract.md 1.5 and 4). Values come from the parameter file; the
//! code holds no defaults (D50).
//!
//! The scheduler's endpoints are private names of the scheduler node
//! (`~/step_command`, `~/step_status`, `~/wiring`), so a module node needs
//! the scheduler's full node name to reach them: proposed parameter
//! `scheduler.node` (e.g. `/vision/pipeline_scheduler`).

use pipeline_scheduler_step::params::{
    scheduler_topics, SchedulerTopics, PARAM_INPUT_BUFFER, PARAM_SCHEDULER_NODE, PARAM_STEP,
    PARAM_WIRING_ENABLED,
};

#[test]
fn parameter_names() {
    assert_eq!(PARAM_STEP, "scheduler.step");
    assert_eq!(PARAM_WIRING_ENABLED, "scheduler.wiring.enabled");
    assert_eq!(PARAM_SCHEDULER_NODE, "scheduler.node");
    // How many request_ids each paired input port keeps (> 0; no default).
    assert_eq!(PARAM_INPUT_BUFFER, "scheduler.input_buffer");
}

#[test]
fn endpoints_are_the_scheduler_nodes_private_names() {
    assert_eq!(
        scheduler_topics("/vision/pipeline_scheduler").unwrap(),
        SchedulerTopics {
            step_command: "/vision/pipeline_scheduler/step_command".to_string(),
            step_status: "/vision/pipeline_scheduler/step_status".to_string(),
            wiring: "/vision/pipeline_scheduler/wiring".to_string(),
        }
    );
    assert_eq!(
        scheduler_topics("/pipeline_scheduler").unwrap().wiring,
        "/pipeline_scheduler/wiring"
    );
}

#[test]
fn scheduler_node_must_be_an_absolute_node_name() {
    for bad in ["", "/", "pipeline_scheduler", "~/pipeline_scheduler", "/vision/pipeline_scheduler/"] {
        assert!(scheduler_topics(bad).is_err(), "{bad:?} must be rejected");
    }
}
