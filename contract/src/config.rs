//! scheduler config.toml: pipeline header, steps, wires and outputs.

use serde::Deserialize;

use crate::{non_empty, ParseError};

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
}

/// One `[[wire]]`: an output port feeding an input port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wire {
    pub from: Endpoint,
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
    pub steps: Vec<Step>,
    pub wires: Vec<Wire>,
    pub outputs: Vec<Output>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    pipeline: RawPipeline,
    #[serde(default)]
    step: Vec<RawStep>,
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
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStep {
    name: String,
    module: String,
    mode: Option<Mode>,
    #[serde(default)]
    after: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawWire {
    from: String,
    to: String,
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
        let mode = raw.pipeline.mode;
        let steps = raw
            .step
            .into_iter()
            .map(|s| {
                non_empty(&s.name, "[[step]].name")?;
                non_empty(&s.module, "[[step]].module")?;
                Ok(Step {
                    name: s.name,
                    module: s.module,
                    mode: s.mode.unwrap_or(mode),
                    after: s.after,
                })
            })
            .collect::<Result<_, ParseError>>()?;
        let wires = raw
            .wire
            .into_iter()
            .map(|w| {
                Ok(Wire {
                    from: Endpoint::parse(&w.from)?,
                    to: Endpoint::parse(&w.to)?,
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
            steps,
            wires,
            outputs,
        })
    }
}
