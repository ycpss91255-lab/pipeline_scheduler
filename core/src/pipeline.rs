//! Static pipeline definition.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Optional per-step settings for [`Pipeline::step_with`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StepOpts {
    pub(crate) timeout_ms: Option<u64>,
    pub(crate) accepts: Vec<String>,
}

impl StepOpts {
    pub fn new() -> Self {
        Self::default()
    }

    /// The step must be DONE within `ms` of its command (G5), or the request times out.
    pub fn timeout_ms(mut self, ms: u64) -> Self {
        self.timeout_ms = Some(ms);
        self
    }

    /// Request param keys this step's module declares under `[request_params]`.
    pub fn accepts(mut self, keys: &[&str]) -> Self {
        self.accepts.extend(keys.iter().map(|k| k.to_string()));
        self
    }
}

#[derive(Debug, Clone)]
pub(crate) struct StepDef {
    pub(crate) name: String,
    /// Predecessors: every one must be DONE (or SKIPPED) before this step runs.
    pub(crate) deps: Vec<String>,
    pub(crate) opts: StepOpts,
}

/// Why a pipeline definition is invalid. Every error names the pipeline
/// (or pipelines) and the step(s) involved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PipelineError {
    DuplicatePipeline { pipeline: String },
    /// One step name used by several pipelines (Command carries no pipeline name).
    StepNameShared { step: String, pipelines: Vec<String> },
    ZeroTimeout { pipeline: String },
    ZeroStepTimeout { pipeline: String, step: String },
    DuplicateStep { pipeline: String, step: String },
    UnknownDependency { pipeline: String, step: String, dependency: String },
    UnknownOutputStep { pipeline: String, output: String, step: String },
    /// The steps on one dependency cycle (sorted).
    Cycle { pipeline: String, steps: Vec<String> },
}

impl fmt::Display for PipelineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PipelineError::DuplicatePipeline { pipeline } => {
                write!(f, "pipeline '{pipeline}' is defined more than once")
            }
            PipelineError::StepNameShared { step, pipelines } => {
                write!(f, "step '{step}' is used by several pipelines: {}", pipelines.join(", "))
            }
            PipelineError::ZeroTimeout { pipeline } => {
                write!(f, "pipeline '{pipeline}': timeout_ms must be greater than 0")
            }
            PipelineError::ZeroStepTimeout { pipeline, step } => {
                write!(f, "pipeline '{pipeline}': step '{step}' timeout_ms must be greater than 0")
            }
            PipelineError::DuplicateStep { pipeline, step } => {
                write!(f, "pipeline '{pipeline}': step '{step}' is defined more than once")
            }
            PipelineError::UnknownDependency { pipeline, step, dependency } => {
                write!(f, "pipeline '{pipeline}': step '{step}' depends on unknown step '{dependency}'")
            }
            PipelineError::UnknownOutputStep { pipeline, output, step } => {
                write!(f, "pipeline '{pipeline}': output '{output}' is produced by unknown step '{step}'")
            }
            PipelineError::Cycle { pipeline, steps } => {
                write!(f, "pipeline '{pipeline}': dependency cycle through steps {}", steps.join(", "))
            }
        }
    }
}

impl std::error::Error for PipelineError {}

/// A named pipeline: steps (in declaration order) with their predecessors,
/// named outputs mapped to the step producing them, and the default request
/// timeout (`[pipeline] timeout_ms`, used when a request gives `deadline_ms = 0`).
#[derive(Debug, Clone)]
pub struct Pipeline {
    pub(crate) name: String,
    pub(crate) timeout_ms: u64,
    pub(crate) steps: Vec<StepDef>,
    outputs: BTreeMap<String, String>,
}

impl Pipeline {
    pub fn new(name: &str, timeout_ms: u64) -> Self {
        Pipeline {
            name: name.to_string(),
            timeout_ms,
            steps: Vec::new(),
            outputs: BTreeMap::new(),
        }
    }

    /// Add step `name`, which runs once all of `deps` are done.
    pub fn step(self, name: &str, deps: &[&str]) -> Self {
        self.step_with(name, deps, StepOpts::new())
    }

    /// Like [`Pipeline::step`], with per-step options.
    pub fn step_with(mut self, name: &str, deps: &[&str], opts: StepOpts) -> Self {
        self.steps.push(StepDef {
            name: name.to_string(),
            deps: deps.iter().map(|d| d.to_string()).collect(),
            opts,
        });
        self
    }

    /// Declare that output `name` is produced by `step`.
    pub fn output(mut self, name: &str, step: &str) -> Self {
        self.outputs.insert(name.to_string(), step.to_string());
        self
    }

    /// Every problem with this one definition (empty if it is a valid DAG).
    pub(crate) fn validate(&self) -> Vec<PipelineError> {
        let pipeline = || self.name.clone();
        let mut errors = Vec::new();
        if self.timeout_ms == 0 {
            errors.push(PipelineError::ZeroTimeout { pipeline: pipeline() });
        }
        let mut names = BTreeSet::new();
        let mut reported = BTreeSet::new();
        for s in &self.steps {
            if !names.insert(s.name.as_str()) && reported.insert(s.name.as_str()) {
                errors.push(PipelineError::DuplicateStep { pipeline: pipeline(), step: s.name.clone() });
            }
            if s.opts.timeout_ms == Some(0) {
                errors.push(PipelineError::ZeroStepTimeout { pipeline: pipeline(), step: s.name.clone() });
            }
        }
        for s in &self.steps {
            for d in &s.deps {
                if !names.contains(d.as_str()) {
                    errors.push(PipelineError::UnknownDependency {
                        pipeline: pipeline(),
                        step: s.name.clone(),
                        dependency: d.clone(),
                    });
                }
            }
        }
        for (output, step) in &self.outputs {
            if !names.contains(step.as_str()) {
                errors.push(PipelineError::UnknownOutputStep {
                    pipeline: pipeline(),
                    output: output.clone(),
                    step: step.clone(),
                });
            }
        }
        errors.extend(
            self.cycles()
                .into_iter()
                .map(|steps| PipelineError::Cycle { pipeline: pipeline(), steps }),
        );
        errors
    }

    /// Groups of steps that lie on a common dependency cycle, each sorted.
    fn cycles(&self) -> Vec<Vec<String>> {
        let mut graph: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for s in &self.steps {
            graph.entry(s.name.as_str()).or_default().extend(s.deps.iter().map(String::as_str));
        }
        // steps reachable from `start` through one or more dependency edges
        let reach = |start: &str| {
            let mut seen = BTreeSet::new();
            let mut stack: Vec<&str> = graph.get(start).into_iter().flatten().copied().collect();
            while let Some(n) = stack.pop() {
                if seen.insert(n) {
                    stack.extend(graph.get(n).into_iter().flatten().copied());
                }
            }
            seen
        };
        let reaches: BTreeMap<&str, BTreeSet<&str>> = graph.keys().map(|&n| (n, reach(n))).collect();
        // n is on a cycle iff it reaches itself; its cycle group is every step
        // it reaches that also reaches it back.
        let mut grouped = BTreeSet::new();
        let mut cycles = Vec::new();
        for (&n, r) in &reaches {
            if !r.contains(n) || grouped.contains(n) {
                continue;
            }
            let group: Vec<&str> = r.iter().copied().filter(|&m| reaches[m].contains(n)).collect();
            grouped.extend(group.iter().copied());
            cycles.push(group.into_iter().map(String::from).collect());
        }
        cycles
    }

    pub(crate) fn step_def(&self, step: &str) -> Option<&StepDef> {
        self.steps.iter().find(|s| s.name == step)
    }

    /// Steps needed for `outputs`: the producing steps and all their ancestors.
    /// Empty `outputs` means every step (D29). Errors name the unknown output.
    pub(crate) fn needed(&self, outputs: &[String]) -> Result<BTreeSet<String>, String> {
        if outputs.is_empty() {
            return Ok(self.steps.iter().map(|s| s.name.clone()).collect());
        }
        let mut stack = outputs
            .iter()
            .map(|o| {
                self.outputs
                    .get(o)
                    .cloned()
                    .ok_or_else(|| format!("unknown output '{o}' in pipeline '{}'", self.name))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut needed = BTreeSet::new();
        while let Some(step) = stack.pop() {
            if needed.insert(step.clone()) {
                stack.extend(self.step_def(&step).into_iter().flat_map(|s| s.deps.iter().cloned()));
            }
        }
        Ok(needed)
    }

    /// Steps that depend on `step`, directly or through other steps.
    pub(crate) fn downstream(&self, step: &str) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        let mut stack = vec![step.to_string()];
        while let Some(n) = stack.pop() {
            for s in &self.steps {
                if s.deps.contains(&n) && found.insert(s.name.clone()) {
                    stack.push(s.name.clone());
                }
            }
        }
        found
    }

    /// The first request param key no step of this pipeline accepts.
    pub(crate) fn undeclared_param<'a>(&self, keys: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
        keys.into_iter()
            .find(|k| !self.steps.iter().any(|s| s.opts.accepts.iter().any(|a| a == k)))
    }
}
