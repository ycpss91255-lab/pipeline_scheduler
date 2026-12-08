//! config.toml + module.toml -> core pipeline.

use pipeline_scheduler_contract::{ModuleSpec, PipelineConfig};
use pipeline_scheduler_core::{Pipeline, StepOpts};

/// What the core gets for one pipeline, in plain data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PipelinePlan {
    pub name: String,
    /// `[pipeline] timeout_ms`.
    pub timeout_ms: u64,
    /// Steps in config order.
    pub steps: Vec<StepPlan>,
    /// (output name, producing step), in config order.
    pub outputs: Vec<(String, String)>,
}

/// One step of a [`PipelinePlan`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepPlan {
    pub name: String,
    /// Upstream steps of the wires into this step (wire order), then `after`;
    /// each once. External inputs add none.
    pub deps: Vec<String>,
    /// `[[step]] timeout_ms`.
    pub timeout_ms: Option<u64>,
    /// Request param keys of the step's module (`[request_params]`).
    pub accepts: Vec<String>,
}

impl PipelinePlan {
    pub fn from_config(config: &PipelineConfig, modules: &[ModuleSpec]) -> Self {
        let steps = config
            .steps
            .iter()
            .map(|step| {
                let mut deps: Vec<String> = Vec::new();
                let upstream = config
                    .wires
                    .iter()
                    .filter(|w| w.to.step == step.name)
                    .map(|w| &w.from.step)
                    .chain(&step.after);
                for dep in upstream {
                    if !deps.contains(dep) {
                        deps.push(dep.clone());
                    }
                }
                let accepts = modules
                    .iter()
                    .find(|m| m.name == step.module)
                    .map(|m| m.request_params.clone())
                    .unwrap_or_default();
                StepPlan {
                    name: step.name.clone(),
                    deps,
                    timeout_ms: step.timeout_ms.map(u64::from),
                    accepts,
                }
            })
            .collect();
        let outputs = config.outputs.iter().map(|o| (o.name.clone(), o.from.step.clone())).collect();
        Self {
            name: config.name.clone(),
            timeout_ms: u64::from(config.timeout_ms),
            steps,
            outputs,
        }
    }

    /// The core `Pipeline` for this plan.
    pub fn to_pipeline(&self) -> Pipeline {
        let mut pipeline = Pipeline::new(&self.name, self.timeout_ms);
        for step in &self.steps {
            let deps: Vec<&str> = step.deps.iter().map(String::as_str).collect();
            let accepts: Vec<&str> = step.accepts.iter().map(String::as_str).collect();
            let mut opts = StepOpts::new().accepts(&accepts);
            if let Some(ms) = step.timeout_ms {
                opts = opts.timeout_ms(ms);
            }
            pipeline = pipeline.step_with(&step.name, &deps, opts);
        }
        for (name, step) in &self.outputs {
            pipeline = pipeline.output(name, step);
        }
        pipeline
    }
}
