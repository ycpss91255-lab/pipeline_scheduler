//! Static pipeline definition.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

#[derive(Debug, Clone)]
pub(crate) struct StepDef {
    pub(crate) name: String,
    /// Predecessors: every one must be DONE (or SKIPPED) before this step runs.
    pub(crate) deps: Vec<String>,
}

/// Why a pipeline definition is invalid. Every error names the step(s) involved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PipelineError {
    DuplicateStep { step: String },
    UnknownDependency { step: String, dependency: String },
    UnknownOutputStep { output: String, step: String },
    /// The steps on one dependency cycle (sorted).
    Cycle { steps: Vec<String> },
}

impl fmt::Display for PipelineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PipelineError::DuplicateStep { step } => write!(f, "step '{step}' is defined more than once"),
            PipelineError::UnknownDependency { step, dependency } => {
                write!(f, "step '{step}' depends on unknown step '{dependency}'")
            }
            PipelineError::UnknownOutputStep { output, step } => {
                write!(f, "output '{output}' is produced by unknown step '{step}'")
            }
            PipelineError::Cycle { steps } => {
                write!(f, "dependency cycle through steps {}", steps.join(", "))
            }
        }
    }
}

impl std::error::Error for PipelineError {}

/// Steps (in declaration order) with their predecessors, and named outputs
/// mapped to the step producing them.
#[derive(Debug, Clone, Default)]
pub struct Pipeline {
    pub(crate) steps: Vec<StepDef>,
    outputs: BTreeMap<String, String>,
}

impl Pipeline {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add step `name`, which runs once all of `deps` are done.
    pub fn step(mut self, name: &str, deps: &[&str]) -> Self {
        self.steps.push(StepDef {
            name: name.to_string(),
            deps: deps.iter().map(|d| d.to_string()).collect(),
        });
        self
    }

    /// Declare that output `name` is produced by `step`.
    pub fn output(mut self, name: &str, step: &str) -> Self {
        self.outputs.insert(name.to_string(), step.to_string());
        self
    }

    /// Every problem with the definition, or Ok if it is a valid DAG.
    pub(crate) fn validate(&self) -> Result<(), Vec<PipelineError>> {
        let mut errors = Vec::new();
        let mut names = BTreeSet::new();
        let mut reported = BTreeSet::new();
        for s in &self.steps {
            if !names.insert(s.name.as_str()) && reported.insert(s.name.as_str()) {
                errors.push(PipelineError::DuplicateStep { step: s.name.clone() });
            }
        }
        for s in &self.steps {
            for d in &s.deps {
                if !names.contains(d.as_str()) {
                    errors.push(PipelineError::UnknownDependency {
                        step: s.name.clone(),
                        dependency: d.clone(),
                    });
                }
            }
        }
        for (output, step) in &self.outputs {
            if !names.contains(step.as_str()) {
                errors.push(PipelineError::UnknownOutputStep {
                    output: output.clone(),
                    step: step.clone(),
                });
            }
        }
        errors.extend(self.cycles().into_iter().map(|steps| PipelineError::Cycle { steps }));
        if errors.is_empty() { Ok(()) } else { Err(errors) }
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

    fn deps_of(&self, step: &str) -> &[String] {
        self.steps
            .iter()
            .find(|s| s.name == step)
            .map(|s| s.deps.as_slice())
            .unwrap_or(&[])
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
                    .ok_or_else(|| format!("unknown output '{o}'"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut needed = BTreeSet::new();
        while let Some(step) = stack.pop() {
            if needed.insert(step.clone()) {
                stack.extend(self.deps_of(&step).iter().cloned());
            }
        }
        Ok(needed)
    }
}
