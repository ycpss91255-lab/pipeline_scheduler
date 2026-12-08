//! module.toml / config.toml parsing and wiring check (pure Rust, no ROS). See issue #2.

mod config;
mod module;
mod wiring;

pub use config::{Endpoint, Mode, Output, PipelineConfig, Step, Wire};
pub use module::{ModuleSpec, Port};
pub use wiring::{check_wiring, WiringError};

/// Error while parsing a module.toml or config.toml.
#[derive(Debug, thiserror::Error)]
pub enum ParseError {
    #[error("invalid TOML: {0}")]
    Toml(#[from] toml::de::Error),
    #[error("invalid endpoint {0:?}: expected \"<step>.<port>\"")]
    Endpoint(String),
}
