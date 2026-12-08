//! Static pipeline definition.

use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone)]
pub(crate) struct StepDef {
    pub(crate) name: String,
    /// Predecessors: every one must be DONE (or SKIPPED) before this step runs.
    pub(crate) deps: Vec<String>,
}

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
