//! Integration package for module nodes (issue #2, 第二刀): a node built
//! from the ros_node-rs template adds it to be directed by the scheduler.
//!
//! The modules here are pure logic, testable without a ROS runtime:
//! - [`command`]: keep the node's own `StepCommand`s, ONCE / CONTINUOUS / STOP.
//! - [`status`]: content of the `StepStatus` reports (time passed in).
//! - [`wiring`]: layer 4, merging `Wiring` announcements over layers 1–3.
//! - [`inputs`]: input pairing by request_id for ONCE commands.
//! - [`params`]: parameter names and the scheduler's endpoint names.
//!
//! [`ros`] is the thin rclrs layer a node uses: [`ros::StepNode`].

pub mod command;
pub mod inputs;
pub mod params;
pub mod ros;
pub mod status;
pub mod wiring;
