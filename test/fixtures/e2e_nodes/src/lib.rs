use std::sync::Arc;

use rclrs::{MandatoryParameter, Node, QoSProfile, QOS_PROFILE_DEFAULT};

pub const PREFIX_PARAM: &str = "processing.prefix";

pub fn string_param(
    node: &Node,
    name: &str,
) -> Result<MandatoryParameter<Arc<str>>, Box<dyn std::error::Error>> {
    node.declare_parameter::<Arc<str>>(name)
        .mandatory()
        .map_err(|e| format!("parameter '{name}': {e}").into())
}

pub fn data_qos() -> QoSProfile {
    QOS_PROFILE_DEFAULT.reliable().volatile().keep_last(10)
}

pub fn process(prefix: &str, input: &str) -> String {
    format!("{prefix}{input}")
}

pub fn request_id_of(data: &str) -> String {
    data.split_once('|')
        .map(|(r, _)| r.to_string())
        .unwrap_or_default()
}

pub fn payload_of(data: &str) -> &str {
    data.split_once('|').map_or(data, |(_, p)| p)
}
