//! module.toml: a module's name and its typed input/output ports.

use serde::Deserialize;

use crate::{non_empty, ParseError};

/// One typed port of a module.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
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
#[serde(deny_unknown_fields)]
struct RawModuleToml {
    module: RawModule,
    #[serde(default)]
    inputs: Vec<Port>,
    #[serde(default)]
    outputs: Vec<Port>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawModule {
    name: String,
}

impl ModuleSpec {
    pub fn from_toml_str(text: &str) -> Result<Self, ParseError> {
        let raw: RawModuleToml = toml::from_str(text)?;
        non_empty(&raw.module.name, "[module].name")?;
        let sides = [
            (&raw.inputs, "[[inputs]].port", "[[inputs]].type"),
            (&raw.outputs, "[[outputs]].port", "[[outputs]].type"),
        ];
        for (ports, port_key, type_key) in sides {
            for p in ports {
                non_empty(&p.port, port_key)?;
                non_empty(&p.ty, type_key)?;
            }
        }
        Ok(Self {
            name: raw.module.name,
            inputs: raw.inputs,
            outputs: raw.outputs,
        })
    }
}
