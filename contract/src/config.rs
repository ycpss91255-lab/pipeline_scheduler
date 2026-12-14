use serde::Deserialize;

use crate::{msg_type, non_empty, ParseError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Realtime,
    OnRequest,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub step: String,
    pub port: String,
}

impl Endpoint {
    fn parse(text: &str) -> Result<Self, ParseError> {
        match text.split_once('.') {
            Some((step, port)) if !step.is_empty() && !port.is_empty() => Ok(Self {
                step: step.into(),
                port: port.into(),
            }),
            _ => Err(ParseError::Endpoint(text.into())),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub name: String,
    pub module: String,
    pub mode: Mode,
    pub after: Vec<String>,
    pub timeout_ms: Option<u32>,
    pub branch: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wire {
    pub from: Endpoint,
    pub to: Endpoint,
    pub topic: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Input {
    pub name: String,
    pub topic: String,
    pub ty: String,
    pub to: Endpoint,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    pub name: String,
    pub from: Endpoint,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PipelineConfig {
    pub name: String,
    pub mode: Mode,
    pub timeout_ms: u32,
    pub select_by: Option<String>,
    pub default_branch: Option<String>,
    pub module_paths: Vec<String>,
    pub steps: Vec<Step>,
    pub inputs: Vec<Input>,
    pub wires: Vec<Wire>,
    pub outputs: Vec<Output>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    pipeline: RawPipeline,
    modules: Option<RawModules>,
    #[serde(default)]
    step: Vec<RawStep>,
    #[serde(default)]
    input: Vec<RawInput>,
    #[serde(default)]
    wire: Vec<RawWire>,
    #[serde(default)]
    output: Vec<RawOutput>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPipeline {
    name: String,
    mode: Mode,
    timeout_ms: u32,
    select_by: Option<String>,
    default_branch: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawModules {
    #[serde(default)]
    paths: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawInput {
    name: String,
    topic: String,
    #[serde(rename = "type")]
    ty: String,
    to: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStep {
    name: String,
    module: String,
    mode: Option<Mode>,
    #[serde(default)]
    after: Vec<String>,
    timeout_ms: Option<u32>,
    branch: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawWire {
    from: String,
    to: String,
    topic: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawOutput {
    name: String,
    from: String,
}

impl PipelineConfig {
    pub fn from_toml_str(text: &str) -> Result<Self, ParseError> {
        let raw: RawConfig = toml::from_str(text)?;
        non_empty(&raw.pipeline.name, "[pipeline].name")?;
        if raw.pipeline.timeout_ms == 0 {
            return Err(ParseError::ZeroTimeout("[pipeline].timeout_ms"));
        }
        if let Some(key) = &raw.pipeline.select_by {
            non_empty(key, "[pipeline].select_by")?;
        }
        if let Some(branch) = &raw.pipeline.default_branch {
            non_empty(branch, "[pipeline].default_branch")?;
        }
        let mode = raw.pipeline.mode;
        let steps: Vec<Step> = raw
            .step
            .into_iter()
            .map(|s| {
                non_empty(&s.name, "[[step]].name")?;
                non_empty(&s.module, "[[step]].module")?;
                if s.timeout_ms == Some(0) {
                    return Err(ParseError::ZeroTimeout("[[step]].timeout_ms"));
                }
                if let Some(branch) = &s.branch {
                    non_empty(branch, "[[step]].branch")?;
                }
                Ok(Step {
                    name: s.name,
                    module: s.module,
                    mode: s.mode.unwrap_or(mode),
                    after: s.after,
                    timeout_ms: s.timeout_ms,
                    branch: s.branch,
                })
            })
            .collect::<Result<_, ParseError>>()?;
        let wires: Vec<Wire> = raw
            .wire
            .into_iter()
            .map(|w| {
                if let Some(topic) = &w.topic {
                    non_empty(topic, "[[wire]].topic")?;
                }
                Ok(Wire {
                    from: Endpoint::parse(&w.from)?,
                    to: Endpoint::parse(&w.to)?,
                    topic: w.topic,
                })
            })
            .collect::<Result<_, ParseError>>()?;
        let inputs = raw
            .input
            .into_iter()
            .map(|i| {
                non_empty(&i.name, "[[input]].name")?;
                non_empty(&i.topic, "[[input]].topic")?;
                msg_type(&i.ty)?;
                Ok(Input {
                    to: Endpoint::parse(&i.to)?,
                    name: i.name,
                    topic: i.topic,
                    ty: i.ty,
                })
            })
            .collect::<Result<_, ParseError>>()?;
        let outputs = raw
            .output
            .into_iter()
            .map(|o| {
                non_empty(&o.name, "[[output]].name")?;
                Ok(Output {
                    from: Endpoint::parse(&o.from)?,
                    name: o.name,
                })
            })
            .collect::<Result<_, ParseError>>()?;
        check_branches(&raw.pipeline, &steps, &wires)?;
        Ok(Self {
            name: raw.pipeline.name,
            mode,
            timeout_ms: raw.pipeline.timeout_ms,
            select_by: raw.pipeline.select_by,
            default_branch: raw.pipeline.default_branch,
            module_paths: raw.modules.map(|m| m.paths).unwrap_or_default(),
            steps,
            inputs,
            wires,
            outputs,
        })
    }
}

fn check_branches(
    pipeline: &RawPipeline,
    steps: &[Step],
    wires: &[Wire],
) -> Result<(), ParseError> {
    if let Some(s) = steps
        .iter()
        .find(|s| s.branch.is_some() && s.mode == Mode::Realtime)
    {
        return Err(ParseError::RealtimeBranch(s.name.clone()));
    }
    if pipeline.select_by.is_none() {
        if pipeline.default_branch.is_some() {
            return Err(ParseError::WithoutSelectBy(
                "[pipeline].default_branch".into(),
            ));
        }
        if let Some(s) = steps.iter().find(|s| s.branch.is_some()) {
            return Err(ParseError::WithoutSelectBy(format!(
                "branch of step {:?}",
                s.name
            )));
        }
        return Ok(());
    }
    let Some(default) = &pipeline.default_branch else {
        return Err(ParseError::MissingDefaultBranch);
    };
    if !steps.iter().any(|s| s.branch.as_ref() == Some(default)) {
        return Err(ParseError::UnknownDefaultBranch(default.clone()));
    }
    let branch_of = |name: &str| {
        steps
            .iter()
            .find(|s| s.name == name)
            .and_then(|s| s.branch.as_deref())
    };
    let deps = wires
        .iter()
        .map(|w| (w.to.step.as_str(), w.from.step.as_str()))
        .chain(
            steps
                .iter()
                .flat_map(|s| s.after.iter().map(|a| (s.name.as_str(), a.as_str()))),
        );
    for (step, dependency) in deps {
        if let (Some(a), Some(b)) = (branch_of(step), branch_of(dependency)) {
            if a != b {
                return Err(ParseError::CrossBranch {
                    step: step.into(),
                    branch: a.into(),
                    dependency: dependency.into(),
                    dependency_branch: b.into(),
                });
            }
        }
    }
    Ok(())
}
