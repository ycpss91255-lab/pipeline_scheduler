//! scheduler config.toml: pipeline header, module paths, steps, external
//! inputs, wires and outputs.

use serde::Deserialize;

use crate::{msg_type, non_empty, ParseError};

/// Run mode of a pipeline or step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Realtime,
    OnRequest,
}

/// `<step>.<port>`, split at the first `.` (both parts non-empty).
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

/// One `[[step]]`; `mode` is already resolved (falls back to `[pipeline].mode`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub name: String,
    pub module: String,
    pub mode: Mode,
    pub after: Vec<String>,
    /// Per-step time limit (ms); `None` uses only the pipeline's.
    pub timeout_ms: Option<u32>,
}

/// One `[[wire]]`: an output port feeding an input port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wire {
    pub from: Endpoint,
    pub to: Endpoint,
    /// Topic override (G2); `None` means the generated name.
    pub topic: Option<String>,
}

/// One `[[input]]`: a topic from outside the pipeline feeding an input port (G1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Input {
    pub name: String,
    pub topic: String,
    pub ty: String,
    pub to: Endpoint,
}

/// One `[[output]]`: a named pipeline output taken from a step's output port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    pub name: String,
    pub from: Endpoint,
}

/// Parsed config.toml.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PipelineConfig {
    pub name: String,
    pub mode: Mode,
    /// Default request time limit (ms), used when `Run.deadline_ms` is 0 (G5).
    pub timeout_ms: u32,
    /// `[modules] paths`: where the module.toml files are (G13); may be empty.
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
        let mode = raw.pipeline.mode;
        let steps = raw
            .step
            .into_iter()
            .map(|s| {
                non_empty(&s.name, "[[step]].name")?;
                non_empty(&s.module, "[[step]].module")?;
                if s.timeout_ms == Some(0) {
                    return Err(ParseError::ZeroTimeout("[[step]].timeout_ms"));
                }
                Ok(Step {
                    name: s.name,
                    module: s.module,
                    mode: s.mode.unwrap_or(mode),
                    after: s.after,
                    timeout_ms: s.timeout_ms,
                })
            })
            .collect::<Result<_, ParseError>>()?;
        let wires = raw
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
        Ok(Self {
            name: raw.pipeline.name,
            mode,
            timeout_ms: raw.pipeline.timeout_ms,
            module_paths: raw.modules.map(|m| m.paths).unwrap_or_default(),
            steps,
            inputs,
            wires,
            outputs,
        })
    }
}
