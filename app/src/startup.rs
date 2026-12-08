//! Startup check over every config.toml.

use std::fmt;
use std::path::PathBuf;

use pipeline_scheduler_contract::{
    check_pipeline, check_topics, wiring_table, Endpoint, ModuleSpec, PipelineConfig, WiringError, WiringWarning,
};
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
    /// One output topic used by two pipelines; `first` is the earlier pipeline.
    SharedTopic { topic: String, first: PipelinePort, second: PipelinePort },
    /// One `[module].name` declared in several module directories.
    DuplicateModule { module: String, paths: Vec<PathBuf> },
    /// The core refused a pipeline the contract check passed.
    Pipeline(PipelineError),
}

/// An output port of a step of one pipeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PipelinePort {
    pub pipeline: String,
    pub port: Endpoint,
}

impl fmt::Display for PipelinePort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{} of pipeline '{}'", self.port.step, self.port.port, self.pipeline)
    }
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
            StartupError::SharedTopic { topic, first, second } => {
                write!(f, "topic {topic:?} is published by {first} and by {second}")
            }
            StartupError::DuplicateModule { module, paths } => {
                let paths: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
                write!(f, "module '{module}' is declared in several directories: {}", paths.join(", "))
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

/// Check every config against `modules`, with topic names under `ns` (the
/// scheduler node's namespace): wiring and topic errors per pipeline (config
/// order), then duplicate pipeline names, step names shared by pipelines,
/// and output topics shared by pipelines.
pub fn check_startup(configs: &[PipelineConfig], modules: &[ModuleSpec], ns: &str) -> StartupReport {
    let mut report = StartupReport::default();
    for config in configs {
        let r = check_pipeline(config, modules);
        let topic_errors = check_topics(config, ns).err().unwrap_or_default();
        let pipeline = || config.name.clone();
        report.errors.extend(
            r.errors
                .into_iter()
                .chain(topic_errors)
                .map(|error| StartupError::Wiring { pipeline: pipeline(), error }),
        );
        report
            .warnings
            .extend(r.warnings.into_iter().map(|warning| StartupWarning { pipeline: pipeline(), warning }));
    }

    // once per name, at its second occurrence
    let duplicates = configs
        .iter()
        .enumerate()
        .filter(|(i, c)| configs[..*i].iter().filter(|earlier| earlier.name == c.name).count() == 1)
        .map(|(_, c)| StartupError::DuplicatePipeline { pipeline: c.name.clone() });
    report.errors.extend(duplicates);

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
    report.errors.extend(shared_topics(configs, ns));
    report
}

/// Output topics used by more than one pipeline: one error per topic and
/// later pipeline, against the first pipeline publishing it.
fn shared_topics(configs: &[PipelineConfig], ns: &str) -> Vec<StartupError> {
    let mut owners: Vec<(String, PipelinePort)> = Vec::new();
    let mut errors = Vec::new();
    for config in configs {
        let mine: Vec<(String, PipelinePort)> = output_topics(config, ns)
            .into_iter()
            .map(|(port, topic)| (topic, PipelinePort { pipeline: config.name.clone(), port }))
            .collect();
        let mut reported: Vec<&str> = Vec::new();
        for (topic, port) in &mine {
            if reported.contains(&topic.as_str()) {
                continue;
            }
            if let Some((_, first)) = owners.iter().find(|(t, _)| t == topic) {
                errors.push(StartupError::SharedTopic { topic: topic.clone(), first: first.clone(), second: port.clone() });
                reported.push(topic);
            }
        }
        for (topic, port) in mine {
            if !owners.iter().any(|(t, _)| *t == topic) {
                owners.push((topic, port));
            }
        }
    }
    errors
}

/// Each output port of `config` (wired or named by `[[output]]`) with its topic.
fn output_topics(config: &PipelineConfig, ns: &str) -> Vec<(Endpoint, String)> {
    let is_output = |ep: &Endpoint| config.wires.iter().any(|w| &w.from == ep) || config.outputs.iter().any(|o| &o.from == ep);
    let mut ports: Vec<(Endpoint, String)> = Vec::new();
    for entry in wiring_table(config, ns) {
        let ep = Endpoint { step: entry.step, port: entry.port };
        if is_output(&ep) && !ports.iter().any(|(p, _)| *p == ep) {
            ports.push((ep, entry.topic));
        }
    }
    ports
}

/// The core scheduler for `configs` and the startup warnings, or the full
/// report when there is any error (the node then refuses to start).
pub fn build_scheduler(
    configs: &[PipelineConfig],
    modules: &[ModuleSpec],
    ns: &str,
) -> Result<(Scheduler, Vec<StartupWarning>), StartupReport> {
    let mut report = check_startup(configs, modules, ns);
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
