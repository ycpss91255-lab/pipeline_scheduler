//! Wiring check: every wire/output/after must resolve, port types must match
//! exactly, every input must be wired exactly once, and steps must not cycle.

use std::collections::{HashMap, HashSet};

use crate::{Endpoint, ModuleSpec, PipelineConfig, Port};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WiringError {
    #[error("type mismatch: {from_step}.{from_port} ({from_type}) -> {to_step}.{to_port} ({to_type})")]
    TypeMismatch {
        from_step: String,
        from_port: String,
        from_type: String,
        to_step: String,
        to_port: String,
        to_type: String,
    },
    #[error("step {step:?} has no output port {port:?}")]
    UnknownOutputPort { step: String, port: String },
    #[error("step {step:?} has no input port {port:?}")]
    UnknownInputPort { step: String, port: String },
    #[error("unknown step {step:?}")]
    UnknownStep { step: String },
    #[error("step {step:?} uses module {module:?}, which has no module.toml")]
    UnknownModule { step: String, module: String },
    #[error("input {step}.{port} is not connected")]
    UnconnectedInput { step: String, port: String },
    #[error("input {step}.{port} is wired more than once")]
    DuplicateInput { step: String, port: String },
    #[error("duplicate step name {step:?}")]
    DuplicateStep { step: String },
    #[error("duplicate output name {name:?}")]
    DuplicateOutput { name: String },
    #[error("cycle between steps: {}", steps.join(", "))]
    Cycle { steps: Vec<String> },
}

/// Check `config` against the given module specs; reports every error found.
pub fn check_wiring(config: &PipelineConfig, modules: &[ModuleSpec]) -> Result<(), Vec<WiringError>> {
    let mut errs = Vec::new();

    let module_by_name: HashMap<&str, &ModuleSpec> =
        modules.iter().map(|m| (m.name.as_str(), m)).collect();

    // Step name -> its module spec (None if the module is unknown). First definition wins.
    let mut order: Vec<&str> = Vec::new();
    let mut steps: HashMap<&str, Option<&ModuleSpec>> = HashMap::new();
    for step in &config.steps {
        if steps.contains_key(step.name.as_str()) {
            errs.push(WiringError::DuplicateStep { step: step.name.clone() });
            continue;
        }
        let spec = module_by_name.get(step.module.as_str()).copied();
        if spec.is_none() {
            errs.push(WiringError::UnknownModule {
                step: step.name.clone(),
                module: step.module.clone(),
            });
        }
        order.push(&step.name);
        steps.insert(&step.name, spec);
    }

    // Resolve an endpoint to a port. Errors are pushed; a step with an unknown
    // module resolves to None silently (already reported as UnknownModule).
    let resolve = |ep: &Endpoint, output: bool, errs: &mut Vec<WiringError>| -> Option<Port> {
        let Some(spec) = steps.get(ep.step.as_str()) else {
            errs.push(WiringError::UnknownStep { step: ep.step.clone() });
            return None;
        };
        let spec = (*spec)?;
        let ports = if output { &spec.outputs } else { &spec.inputs };
        let found = ports.iter().find(|p| p.port == ep.port).cloned();
        if found.is_none() {
            let (step, port) = (ep.step.clone(), ep.port.clone());
            errs.push(if output {
                WiringError::UnknownOutputPort { step, port }
            } else {
                WiringError::UnknownInputPort { step, port }
            });
        }
        found
    };

    let mut connected: HashSet<(&str, &str)> = HashSet::new();
    for wire in &config.wires {
        let from = resolve(&wire.from, true, &mut errs);
        let to = resolve(&wire.to, false, &mut errs);
        let (Some(from), Some(to)) = (from, to) else { continue };
        if from.ty != to.ty {
            errs.push(WiringError::TypeMismatch {
                from_step: wire.from.step.clone(),
                from_port: wire.from.port.clone(),
                from_type: from.ty,
                to_step: wire.to.step.clone(),
                to_port: wire.to.port.clone(),
                to_type: to.ty,
            });
        }
        if !connected.insert((&wire.to.step, &wire.to.port)) {
            errs.push(WiringError::DuplicateInput {
                step: wire.to.step.clone(),
                port: wire.to.port.clone(),
            });
        }
    }

    let mut output_names: HashSet<&str> = HashSet::new();
    for out in &config.outputs {
        if !output_names.insert(&out.name) {
            errs.push(WiringError::DuplicateOutput { name: out.name.clone() });
        }
        resolve(&out.from, true, &mut errs);
    }

    for step in &config.steps {
        for dep in &step.after {
            if !steps.contains_key(dep.as_str()) {
                errs.push(WiringError::UnknownStep { step: dep.clone() });
            }
        }
    }

    for name in &order {
        if let Some(spec) = steps[name] {
            for input in &spec.inputs {
                if !connected.contains(&(*name, input.port.as_str())) {
                    errs.push(WiringError::UnconnectedInput {
                        step: name.to_string(),
                        port: input.port.clone(),
                    });
                }
            }
        }
    }

    errs.extend(find_cycles(config, &order, &steps));

    if errs.is_empty() {
        Ok(())
    } else {
        Err(errs)
    }
}

/// One `Cycle` error per strongly connected component that contains a cycle.
/// Edges: wire from-step -> to-step, and `after` dep -> step (known steps only).
fn find_cycles<T>(config: &PipelineConfig, order: &[&str], steps: &HashMap<&str, T>) -> Vec<WiringError> {
    let mut succ: HashMap<&str, HashSet<&str>> = HashMap::new();
    let mut add = |a: &str, b: &str| {
        if let (Some((a, _)), Some((b, _))) = (steps.get_key_value(a), steps.get_key_value(b)) {
            succ.entry(*a).or_default().insert(*b);
        }
    };
    for wire in &config.wires {
        add(&wire.from.step, &wire.to.step);
    }
    for step in &config.steps {
        for dep in &step.after {
            add(dep, &step.name);
        }
    }

    let reach = |start: &str| -> HashSet<&str> {
        let mut seen = HashSet::new();
        let mut stack: Vec<&str> = succ.get(start).into_iter().flatten().copied().collect();
        while let Some(n) = stack.pop() {
            if seen.insert(n) {
                stack.extend(succ.get(n).into_iter().flatten().copied());
            }
        }
        seen
    };
    let reachable: HashMap<&str, HashSet<&str>> = order.iter().map(|n| (*n, reach(n))).collect();

    let mut assigned: HashSet<&str> = HashSet::new();
    let mut errs = Vec::new();
    for a in order {
        if assigned.contains(a) || !reachable[a].contains(a) {
            continue;
        }
        let comp: Vec<&str> = order
            .iter()
            .copied()
            .filter(|b| reachable[a].contains(b) && reachable[b].contains(a))
            .collect();
        assigned.extend(&comp);
        errs.push(WiringError::Cycle {
            steps: comp.iter().map(|s| s.to_string()).collect(),
        });
    }
    errs
}
