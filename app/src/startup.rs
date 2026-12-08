//! Startup check over every config.toml.

use std::fmt;

use pipeline_scheduler_contract::{check_pipeline, ModuleSpec, PipelineConfig, WiringError, WiringWarning};
use pipeline_scheduler_core::{PipelineError, Scheduler};

use crate::PipelinePlan;

/// A problem that stops the scheduler from starting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartupError {
    /// `check_pipeline` error of one pipeline.
    Wiring { pipeline: String, error: WiringError },
    /// Two configs with the same pipeline name.
    DuplicatePipeline { pipeline: String },
    /// One step name in several pipelines (a StepCommand carries no pipeline name).
    StepNameShared { step: String, pipelines: Vec<String> },
    /// The core refused a pipeline the contract check passed.
    Pipeline(PipelineError),
}

impl fmt::Display for StartupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StartupError::Wiring { pipeline, error } => write!(f, "pipeline '{pipeline}': {error}"),
            StartupError::DuplicatePipeline { pipeline } => {
                write!(f, "pipeline '{pipeline}' is defined more than once")
            }
            StartupError::StepNameShared { step, pipelines } => {
                write!(f, "step '{step}' is used by several pipelines: {}", pipelines.join(", "))
            }
            StartupError::Pipeline(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for StartupError {}

/// A `check_pipeline` warning of one pipeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartupWarning {
    pub pipeline: String,
    pub warning: WiringWarning,
}

impl fmt::Display for StartupWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "pipeline '{}': {}", self.pipeline, self.warning)
    }
}

/// Every error and warning found at startup.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StartupReport {
    pub errors: Vec<StartupError>,
    pub warnings: Vec<StartupWarning>,
}

impl StartupReport {
    /// No error (warnings allowed).
    pub fn is_ok(&self) -> bool {
        self.errors.is_empty()
    }
}

/// Check every config against `modules`: wiring errors per pipeline (config
/// order), then duplicate pipeline names, then step names shared by pipelines.
pub fn check_startup(configs: &[PipelineConfig], modules: &[ModuleSpec]) -> StartupReport {
    let mut report = StartupReport::default();
    for config in configs {
        let r = check_pipeline(config, modules);
        let pipeline = || config.name.clone();
        report
            .errors
            .extend(r.errors.into_iter().map(|error| StartupError::Wiring { pipeline: pipeline(), error }));
        report
            .warnings
            .extend(r.warnings.into_iter().map(|warning| StartupWarning { pipeline: pipeline(), warning }));
    }

    let mut names: Vec<&str> = Vec::new();
    let mut duplicates: Vec<&str> = Vec::new();
    for config in configs {
        if names.contains(&config.name.as_str()) {
            if !duplicates.contains(&config.name.as_str()) {
                duplicates.push(&config.name);
            }
        } else {
            names.push(&config.name);
        }
    }
    report
        .errors
        .extend(duplicates.into_iter().map(|p| StartupError::DuplicatePipeline { pipeline: p.into() }));

    // step name -> distinct pipelines using it, in first-use order
    let mut users: Vec<(&str, Vec<String>)> = Vec::new();
    for config in configs {
        for step in &config.steps {
            match users.iter_mut().find(|(s, _)| *s == step.name) {
                Some((_, pipelines)) => {
                    if !pipelines.contains(&config.name) {
                        pipelines.push(config.name.clone());
                    }
                }
                None => users.push((&step.name, vec![config.name.clone()])),
            }
        }
    }
    report.errors.extend(
        users
            .into_iter()
            .filter(|(_, pipelines)| pipelines.len() > 1)
            .map(|(step, pipelines)| StartupError::StepNameShared { step: step.into(), pipelines }),
    );
    report
}

/// The core scheduler for `configs` and the startup warnings, or the full
/// report when there is any error (the node then refuses to start).
pub fn build_scheduler(
    configs: &[PipelineConfig],
    modules: &[ModuleSpec],
) -> Result<(Scheduler, Vec<StartupWarning>), StartupReport> {
    let mut report = check_startup(configs, modules);
    if !report.is_ok() {
        return Err(report);
    }
    let pipelines = configs.iter().map(|c| PipelinePlan::from_config(c, modules).to_pipeline()).collect();
    match Scheduler::new(pipelines) {
        Ok(scheduler) => Ok((scheduler, report.warnings)),
        Err(errors) => {
            report.errors.extend(errors.into_iter().map(StartupError::Pipeline));
            Err(report)
        }
    }
}
