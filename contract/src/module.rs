//! module.toml: a module's name and its typed input/output ports.

use serde::Deserialize;

use crate::ParseError;

/// One typed port of a module.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Port {
    pub port: String,
    #[serde(rename = "type")]
    pub ty: String,
}

/// Parsed module.toml.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleSpec {
    pub name: String,
    pub inputs: Vec<Port>,
    pub outputs: Vec<Port>,
}

#[derive(Deserialize)]
struct RawModuleToml {
    module: RawModule,
    #[serde(default)]
    inputs: Vec<Port>,
    #[serde(default)]
    outputs: Vec<Port>,
}

#[derive(Deserialize)]
struct RawModule {
    name: String,
}

impl ModuleSpec {
    pub fn from_toml_str(text: &str) -> Result<Self, ParseError> {
        let raw: RawModuleToml = toml::from_str(text)?;
        Ok(Self {
            name: raw.module.name,
            inputs: raw.inputs,
            outputs: raw.outputs,
        })
    }
}
