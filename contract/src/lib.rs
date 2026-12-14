mod config;
mod module;
mod params;
mod topics;
mod wiring;

pub use config::{Endpoint, Input, Mode, Output, PipelineConfig, Step, Wire};
pub use module::{ModuleSpec, Port};
pub use params::{check_request_params, RequestParamError};
pub use topics::{check_topics, wire_topics, wiring_table, WiringEntry};
pub use wiring::{check_pipeline, check_wiring, PipelineReport, Ref, WiringError, WiringWarning};

#[derive(Debug, thiserror::Error)]
pub enum ParseError {
    #[error("invalid TOML: {0}")]
    Toml(#[from] toml::de::Error),
    #[error("invalid endpoint {0:?}: expected \"<step>.<port>\"")]
    Endpoint(String),
    #[error("{0} must not be empty")]
    EmptyName(&'static str),
    #[error("invalid message type {0:?}: expected \"<pkg>/msg/<Type>\"")]
    MsgType(String),
    #[error("{0} must be greater than 0")]
    ZeroTimeout(&'static str),
    #[error("port {0:?} is declared as both an input and an output")]
    SharedPortName(String),
    #[error("[pipeline].select_by is set but [pipeline].default_branch is missing")]
    MissingDefaultBranch,
    #[error("[pipeline].default_branch {0:?} is not the branch of any step")]
    UnknownDefaultBranch(String),
    #[error("{0} requires [pipeline].select_by")]
    WithoutSelectBy(String),
    #[error("realtime step {0:?} must not have a branch")]
    RealtimeBranch(String),
    #[error("step {step:?} of branch {branch:?} depends on step {dependency:?} of another branch {dependency_branch:?}")]
    CrossBranch {
        step: String,
        branch: String,
        dependency: String,
        dependency_branch: String,
    },
}

pub(crate) fn non_empty(value: &str, what: &'static str) -> Result<(), ParseError> {
    if value.is_empty() {
        Err(ParseError::EmptyName(what))
    } else {
        Ok(())
    }
}

pub(crate) fn msg_type(ty: &str) -> Result<(), ParseError> {
    match ty.split('/').collect::<Vec<_>>()[..] {
        [pkg, "msg", name] if !pkg.is_empty() && !name.is_empty() => Ok(()),
        _ => Err(ParseError::MsgType(ty.into())),
    }
}
