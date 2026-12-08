//! Topic names (G2) and the wiring table the scheduler announces (G3, G9).

use crate::{Endpoint, PipelineConfig};

/// One port of one step and the topic it is wired to (`msg/WiringEntry`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WiringEntry {
    pub step: String,
    pub port: String,
    pub topic: String,
}

/// Generated topic of an output port: `/<ns>/<pipeline>/<step>/<port>`.
fn default_topic(config: &PipelineConfig, ns: &str, from: &Endpoint) -> String {
    let ns = ns.trim_matches('/');
    let prefix = if ns.is_empty() { String::new() } else { format!("/{ns}") };
    format!("{prefix}/{}/{}/{}", config.name, from.step, from.port)
}

/// Topic of each `[[wire]]`, in config order: its `topic` override if set,
/// otherwise the generated name of its producing port.
pub fn wire_topics(config: &PipelineConfig, ns: &str) -> Vec<String> {
    config
        .wires
        .iter()
        .map(|w| w.topic.clone().unwrap_or_else(|| default_topic(config, ns, &w.from)))
        .collect()
}

/// Full wiring table: one entry per connected (step, port), in config order.
/// Wires give both ends; `[[input]]` gives its external topic; an output port
/// used only by `[[output]]` gets its generated topic.
pub fn wiring_table(config: &PipelineConfig, ns: &str) -> Vec<WiringEntry> {
    let mut table: Vec<WiringEntry> = Vec::new();
    let mut push = |ep: &Endpoint, topic: String| {
        let e = WiringEntry { step: ep.step.clone(), port: ep.port.clone(), topic };
        if !table.contains(&e) {
            table.push(e);
        }
    };
    for (wire, topic) in config.wires.iter().zip(wire_topics(config, ns)) {
        push(&wire.from, topic.clone());
        push(&wire.to, topic);
    }
    for input in &config.inputs {
        push(&input.to, input.topic.clone());
    }
    // Output ports not wired anywhere (a wired one already has its topic).
    let wired_from: Vec<&Endpoint> = config.wires.iter().map(|w| &w.from).collect();
    for out in config.outputs.iter().filter(|o| !wired_from.contains(&&o.from)) {
        push(&out.from, default_topic(config, ns, &out.from));
    }
    table
}
