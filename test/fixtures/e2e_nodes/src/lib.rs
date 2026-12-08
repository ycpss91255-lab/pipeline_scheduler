//! Parts of the ros_node-rs example node both fixture nodes share: the
//! mandatory parameters (topic of each port, prefix; values from the
//! parameter file, none in code) and the processing (prefix the input).

use std::sync::Arc;

use rclrs::{MandatoryParameter, Node, QoSProfile, QOS_PROFILE_DEFAULT};

pub const PREFIX_PARAM: &str = "processing.prefix";

/// A mandatory string parameter; keep the handle while the node runs.
pub fn string_param(
    node: &Node,
    name: &str,
) -> Result<MandatoryParameter<Arc<str>>, Box<dyn std::error::Error>> {
    node.declare_parameter::<Arc<str>>(name)
        .mandatory()
        .map_err(|e| format!("parameter '{name}': {e}").into())
}

/// Between processing stages: reliable, volatile, keep last 10.
pub fn data_qos() -> QoSProfile {
    QOS_PROFILE_DEFAULT.reliable().volatile().keep_last(10)
}

/// The example node's processing (node_core::Prefixer).
pub fn process(prefix: &str, input: &str) -> String {
    format!("{prefix}{input}")
}
