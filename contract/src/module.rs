//! module.toml: a module's name, its typed input/output ports and the
//! request parameters it reads.

use serde::Deserialize;

use crate::{msg_type, non_empty, ParseError};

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
    /// `Run.params` keys this module reads (`[request_params] keys`).
    pub request_params: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawModuleToml {
    module: RawModule,
    #[serde(default)]
    inputs: Vec<Port>,
    #[serde(default)]
    outputs: Vec<Port>,
    request_params: Option<RawRequestParams>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRequestParams {
    #[serde(default)]
    keys: Vec<String>,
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
                msg_type(&p.ty)?;
            }
        }
        if let Some(p) = raw.inputs.iter().find(|i| raw.outputs.iter().any(|o| o.port == i.port)) {
            return Err(ParseError::SharedPortName(p.port.clone()));
        }
        let request_params = raw.request_params.map(|r| r.keys).unwrap_or_default();
        for key in &request_params {
            non_empty(key, "[request_params].keys")?;
        }
        Ok(Self {
            name: raw.module.name,
            inputs: raw.inputs,
            outputs: raw.outputs,
            request_params,
        })
    }
}
