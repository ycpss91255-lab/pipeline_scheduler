//! Scheduler node of `pipeline_scheduler` (issue #1): the ROS layer around
//! the pure-Rust app / contract / core crates. Needs a sourced ROS
//! environment (ROS_DISTRO, AMENT_PREFIX_PATH) to build.
//!
//! - [`load`]: read the config.toml files and their module.toml files and
//!   build the core scheduler (startup check).
//! - [`params`], [`ready`], [`shutdown`]: node conventions of the
//!   ros_node-rs template (parameter layers, ready file, normal exit).

pub use rclrs;

pub mod load;
pub mod params;
pub mod ready;
pub mod shutdown;
