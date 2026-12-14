use std::collections::HashMap;

use crate::{Endpoint, PipelineConfig, WiringError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WiringEntry {
    pub step: String,
    pub port: String,
    pub topic: String,
}

fn default_topic(config: &PipelineConfig, ns: &str, from: &Endpoint) -> String {
    let ns = ns.trim_matches('/');
    let prefix = if ns.is_empty() {
        String::new()
    } else {
        format!("/{ns}")
    };
    format!("{prefix}/{}/{}/{}", config.name, from.step, from.port)
}

pub fn wire_topics(config: &PipelineConfig, ns: &str) -> Vec<String> {
    config
        .wires
        .iter()
        .map(|w| {
            w.topic
                .clone()
                .unwrap_or_else(|| default_topic(config, ns, &w.from))
        })
        .collect()
}

pub fn check_topics(config: &PipelineConfig, ns: &str) -> Result<(), Vec<WiringError>> {
    let mut errs = Vec::new();
    let mut owner: HashMap<String, Endpoint> = HashMap::new();
    for (port, topic) in output_topics(config, ns) {
        if let Some(input) = config.inputs.iter().find(|i| i.topic == topic) {
            errs.push(WiringError::OutputTopicIsInput {
                step: port.step.clone(),
                port: port.port.clone(),
                topic: topic.clone(),
                input: input.name.clone(),
            });
        }
        match owner.get(&topic) {
            Some(first) => errs.push(WiringError::TopicCollision {
                topic,
                first: first.clone(),
                second: port,
            }),
            None => {
                owner.insert(topic, port);
            }
        }
    }
    if errs.is_empty() {
        Ok(())
    } else {
        Err(errs)
    }
}

fn output_topics(config: &PipelineConfig, ns: &str) -> Vec<(Endpoint, String)> {
    let mut ports: Vec<(Endpoint, String)> = Vec::new();
    let wired = config
        .wires
        .iter()
        .map(|w| &w.from)
        .zip(wire_topics(config, ns));
    let only_output = config
        .outputs
        .iter()
        .map(|o| (&o.from, default_topic(config, ns, &o.from)));
    for (ep, topic) in wired.chain(only_output) {
        if !ports.iter().any(|(p, _)| p == ep) {
            ports.push((ep.clone(), topic));
        }
    }
    ports
}

pub fn wiring_table(config: &PipelineConfig, ns: &str) -> Vec<WiringEntry> {
    let mut table: Vec<WiringEntry> = Vec::new();
    let mut push = |ep: &Endpoint, topic: String| {
        let e = WiringEntry {
            step: ep.step.clone(),
            port: ep.port.clone(),
            topic,
        };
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
    let wired_from: Vec<&Endpoint> = config.wires.iter().map(|w| &w.from).collect();
    for out in config
        .outputs
        .iter()
        .filter(|o| !wired_from.contains(&&o.from))
    {
        push(&out.from, default_topic(config, ns, &out.from));
    }
    table
}
