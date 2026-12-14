use std::collections::HashSet;

use crate::{ModuleSpec, PipelineConfig};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RequestParamError {
    #[error("request parameter {key:?} is not declared by any module of the pipeline")]
    Undeclared { key: String },
}

pub fn check_request_params(
    config: &PipelineConfig,
    modules: &[ModuleSpec],
    keys: &[String],
) -> Result<(), Vec<RequestParamError>> {
    let used: HashSet<&str> = config.steps.iter().map(|s| s.module.as_str()).collect();
    let declared: HashSet<&str> = modules
        .iter()
        .filter(|m| used.contains(m.name.as_str()))
        .flat_map(|m| m.request_params.iter().map(String::as_str))
        .chain(config.select_by.as_deref())
        .collect();
    let errs: Vec<_> = keys
        .iter()
        .filter(|k| !declared.contains(k.as_str()))
        .map(|k| RequestParamError::Undeclared { key: k.clone() })
        .collect();
    if errs.is_empty() {
        Ok(())
    } else {
        Err(errs)
    }
}
