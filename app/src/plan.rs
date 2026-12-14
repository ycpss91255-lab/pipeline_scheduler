use pipeline_scheduler_contract::{Mode, ModuleSpec, PipelineConfig};
use pipeline_scheduler_core::{Pipeline, StepOpts};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PipelinePlan {
    pub name: String,
    pub timeout_ms: u64,
    pub steps: Vec<StepPlan>,
    pub outputs: Vec<(String, String)>,
    pub select_by: Option<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepPlan {
    pub name: String,
    pub deps: Vec<String>,
    pub timeout_ms: Option<u64>,
    pub accepts: Vec<String>,
    pub realtime: bool,
    pub branch: Option<String>,
    pub inputs: Vec<(String, String)>,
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
                    realtime: step.mode == Mode::Realtime,
                    branch: step.branch.clone(),
                    inputs: config
                        .wires
                        .iter()
                        .filter(|w| w.to.step == step.name)
                        .map(|w| (w.to.port.clone(), w.from.step.clone()))
                        .collect(),
                }
            })
            .collect();
        let outputs = config
            .outputs
            .iter()
            .map(|o| (o.name.clone(), o.from.step.clone()))
            .collect();
        Self {
            name: config.name.clone(),
            timeout_ms: u64::from(config.timeout_ms),
            steps,
            outputs,
            select_by: config.select_by.clone().zip(config.default_branch.clone()),
        }
    }

    pub fn to_pipeline(&self) -> Pipeline {
        let mut pipeline = Pipeline::new(&self.name, self.timeout_ms);
        if let Some((key, default_branch)) = &self.select_by {
            pipeline = pipeline.select_by(key, default_branch);
        }
        for step in &self.steps {
            let deps: Vec<&str> = step.deps.iter().map(String::as_str).collect();
            let accepts: Vec<&str> = step.accepts.iter().map(String::as_str).collect();
            let mut opts = StepOpts::new().accepts(&accepts);
            if let Some(ms) = step.timeout_ms {
                opts = opts.timeout_ms(ms);
            }
            if step.realtime {
                opts = opts.realtime();
            }
            if let Some(branch) = &step.branch {
                opts = opts.branch(branch);
            }
            for (port, from) in &step.inputs {
                opts = opts.input(port, from);
            }
            pipeline = pipeline.step_with(&step.name, &deps, opts);
        }
        for (name, step) in &self.outputs {
            pipeline = pipeline.output(name, step);
        }
        pipeline
    }
}
