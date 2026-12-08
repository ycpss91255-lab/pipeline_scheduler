//! Wiring check: every wire/output/after must resolve, port types must match
//! exactly, every input must be wired exactly once, and steps must not cycle.
//!
//! Conventions (decided in GREEN, see issue #2 review):
//! - A step name defined twice reports `DuplicateStep`; only the first definition is used.
//! - A step whose module has no module.toml reports `UnknownModule` once; its ports are
//!   not checked further (no cascade of port errors).
//! - An input counts as wired when the wire's `to` end resolves to an existing input
//!   port, even if the `from` end is bad (that error is reported on its own).
//! - Unknown steps/ports carry a `Ref` saying where they were referenced.
//! - Duplicate port names on one side of a module report `DuplicatePort`.
//! - `wire` and `after` are both ordering edges; each strongly connected component
//!   with a cycle reports one `Cycle`.
//! - An `[[input]]` (G1) connects its target input like a wire; wires are checked
//!   first, so an input also fed by a wire reports `DuplicateInput` once.
//! - A wire from an `on_request` step into a `realtime` step is an error (G15);
//!   the other direction is allowed. Reported once per step pair.
//! - One output port has one topic: all wires from it must carry the same
//!   `topic` override, or none (`ConflictingTopics`, once per port).
//! - A step that no `[[output]]` depends on (through wires or `after`) is a
//!   warning, not an error (G14); see [`check_pipeline`].

use std::collections::{HashMap, HashSet};
use std::fmt;

use crate::{Endpoint, Mode, ModuleSpec, PipelineConfig, Port};

/// Where a step or port was referenced in config.toml.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ref {
    /// `[[wire]]` number `index` (0-based, config order).
    Wire { index: usize },
    /// `[[output]]` with this name.
    Output { name: String },
    /// The `after` list of this step.
    After { step: String },
    /// `[[input]]` with this name.
    Input { name: String },
}

impl fmt::Display for Ref {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ref::Wire { index } => write!(f, "wire[{index}]"),
            Ref::Output { name } => write!(f, "output {name:?}"),
            Ref::After { step } => write!(f, "after of step {step:?}"),
            Ref::Input { name } => write!(f, "input {name:?}"),
        }
    }
}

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
    #[error("input {input:?} ({input_type}) -> {to_step}.{to_port} ({to_type}): type mismatch")]
    InputTypeMismatch {
        input: String,
        input_type: String,
        to_step: String,
        to_port: String,
        to_type: String,
    },
    #[error("output {step}.{port} is wired with different topics: {}", fmt_topics(topics))]
    ConflictingTopics {
        step: String,
        port: String,
        /// Distinct topics in config order; `None` is the generated default.
        topics: Vec<Option<String>>,
    },
    #[error("outputs {}.{} and {}.{} both publish on topic {topic:?}", first.step, first.port, second.step, second.port)]
    TopicCollision { topic: String, first: Endpoint, second: Endpoint },
    #[error("output {step}.{port} publishes on topic {topic:?}, which is the topic of input {input:?}")]
    OutputTopicIsInput { step: String, port: String, topic: String, input: String },
    #[error("on_request step {from_step:?} feeds realtime step {to_step:?}")]
    OnRequestFeedsRealtime { from_step: String, to_step: String },
    #[error("{at}: step {step:?} has no output port {port:?}")]
    UnknownOutputPort { step: String, port: String, at: Ref },
    #[error("{at}: step {step:?} has no input port {port:?}")]
    UnknownInputPort { step: String, port: String, at: Ref },
    #[error("{at}: unknown step {step:?}")]
    UnknownStep { step: String, at: Ref },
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
    #[error("module {module:?} declares port {port:?} more than once on the same side")]
    DuplicatePort { module: String, port: String },
}

fn fmt_topics(topics: &[Option<String>]) -> String {
    topics
        .iter()
        .map(|t| t.as_ref().map_or_else(|| "default".to_string(), |t| format!("{t:?}")))
        .collect::<Vec<_>>()
        .join(", ")
}

/// A finding that does not make the config invalid.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WiringWarning {
    #[error("step {step:?} is not upstream of any output")]
    UnusedStep { step: String },
}

/// Result of [`check_pipeline`]: every error and every warning.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PipelineReport {
    pub errors: Vec<WiringError>,
    pub warnings: Vec<WiringWarning>,
}

/// [`check_wiring`] plus warnings (G14: steps no output depends on).
pub fn check_pipeline(config: &PipelineConfig, modules: &[ModuleSpec]) -> PipelineReport {
    PipelineReport {
        errors: check_wiring(config, modules).err().unwrap_or_default(),
        warnings: unused_steps(config),
    }
}

/// Check `config` against the given module specs; reports every error found.
pub fn check_wiring(config: &PipelineConfig, modules: &[ModuleSpec]) -> Result<(), Vec<WiringError>> {
    let mut errs = Vec::new();
    check_module_ports(modules, &mut errs);
    let steps = StepTable::build(config, modules, &mut errs);
    let mut wired = check_wires(config, &steps, &mut errs);
    check_inputs(config, &steps, &mut wired, &mut errs);
    check_modes(config, &mut errs);
    check_topics(config, &mut errs);
    check_outputs(config, &steps, &mut errs);
    check_after(config, &steps, &mut errs);
    check_unconnected_inputs(&steps, &wired, &mut errs);
    errs.extend(find_cycles(config, &steps));

    if errs.is_empty() {
        Ok(())
    } else {
        Err(errs)
    }
}

#[derive(Clone, Copy)]
enum Direction {
    Input,
    Output,
}

impl Direction {
    fn ports(self, spec: &ModuleSpec) -> &[Port] {
        match self {
            Direction::Input => &spec.inputs,
            Direction::Output => &spec.outputs,
        }
    }

    fn unknown_port(self, ep: &Endpoint, at: Ref) -> WiringError {
        let (step, port) = (ep.step.clone(), ep.port.clone());
        match self {
            Direction::Input => WiringError::UnknownInputPort { step, port, at },
            Direction::Output => WiringError::UnknownOutputPort { step, port, at },
        }
    }
}

/// The pipeline's steps in config order, each with its module spec
/// (`None` when the module is unknown).
struct StepTable<'a> {
    order: Vec<&'a str>,
    spec: HashMap<&'a str, Option<&'a ModuleSpec>>,
}

impl<'a> StepTable<'a> {
    /// Index steps; reports `DuplicateStep` and `UnknownModule`.
    fn build(config: &'a PipelineConfig, modules: &'a [ModuleSpec], errs: &mut Vec<WiringError>) -> Self {
        let module_by_name: HashMap<&str, &ModuleSpec> =
            modules.iter().map(|m| (m.name.as_str(), m)).collect();
        let mut table = Self { order: Vec::new(), spec: HashMap::new() };
        for step in &config.steps {
            if table.contains(&step.name) {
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
            table.order.push(&step.name);
            table.spec.insert(&step.name, spec);
        }
        table
    }

    fn contains(&self, step: &str) -> bool {
        self.spec.contains_key(step)
    }

    /// Known steps (with a known module), in config order.
    fn with_spec(&self) -> impl Iterator<Item = (&'a str, &'a ModuleSpec)> + '_ {
        self.order
            .iter()
            .filter_map(|name| self.spec[name].map(|spec| (*name, spec)))
    }

    /// Resolve `ep` to a port on the given side. Pushes `UnknownStep` or
    /// `Unknown{Input,Output}Port`; a step with an unknown module resolves to
    /// `None` silently (already reported as `UnknownModule`).
    fn resolve(&self, ep: &Endpoint, dir: Direction, at: Ref, errs: &mut Vec<WiringError>) -> Option<&'a Port> {
        let Some(spec) = self.spec.get(ep.step.as_str()) else {
            errs.push(WiringError::UnknownStep { step: ep.step.clone(), at });
            return None;
        };
        let found = dir.ports((*spec)?).iter().find(|p| p.port == ep.port);
        if found.is_none() {
            errs.push(dir.unknown_port(ep, at));
        }
        found
    }
}

/// Check each wire's ends and types; returns the set of wired `(step, input port)`.
fn check_wires<'c>(
    config: &'c PipelineConfig,
    steps: &StepTable,
    errs: &mut Vec<WiringError>,
) -> HashSet<(&'c str, &'c str)> {
    let mut wired = HashSet::new();
    for (index, wire) in config.wires.iter().enumerate() {
        let from = steps.resolve(&wire.from, Direction::Output, Ref::Wire { index }, errs);
        let Some(to) = steps.resolve(&wire.to, Direction::Input, Ref::Wire { index }, errs) else {
            continue;
        };
        if !wired.insert((wire.to.step.as_str(), wire.to.port.as_str())) {
            errs.push(WiringError::DuplicateInput {
                step: wire.to.step.clone(),
                port: wire.to.port.clone(),
            });
        }
        let Some(from) = from else { continue };
        if from.ty != to.ty {
            errs.push(WiringError::TypeMismatch {
                from_step: wire.from.step.clone(),
                from_port: wire.from.port.clone(),
                from_type: from.ty.clone(),
                to_step: wire.to.step.clone(),
                to_port: wire.to.port.clone(),
                to_type: to.ty.clone(),
            });
        }
    }
    wired
}

/// Check each `[[input]]`'s target and type; adds the targets to `wired`.
fn check_inputs<'c>(
    config: &'c PipelineConfig,
    steps: &StepTable,
    wired: &mut HashSet<(&'c str, &'c str)>,
    errs: &mut Vec<WiringError>,
) {
    for input in &config.inputs {
        let at = Ref::Input { name: input.name.clone() };
        let Some(to) = steps.resolve(&input.to, Direction::Input, at, errs) else {
            continue;
        };
        if !wired.insert((input.to.step.as_str(), input.to.port.as_str())) {
            errs.push(WiringError::DuplicateInput {
                step: input.to.step.clone(),
                port: input.to.port.clone(),
            });
        }
        if input.ty != to.ty {
            errs.push(WiringError::InputTypeMismatch {
                input: input.name.clone(),
                input_type: input.ty.clone(),
                to_step: input.to.step.clone(),
                to_port: input.to.port.clone(),
                to_type: to.ty.clone(),
            });
        }
    }
}

/// All wires from one output port must agree on its topic.
fn check_topics(config: &PipelineConfig, errs: &mut Vec<WiringError>) {
    let mut ports: Vec<(&Endpoint, Vec<Option<String>>)> = Vec::new();
    for wire in &config.wires {
        let i = match ports.iter().position(|(ep, _)| *ep == &wire.from) {
            Some(i) => i,
            None => {
                ports.push((&wire.from, Vec::new()));
                ports.len() - 1
            }
        };
        if !ports[i].1.contains(&wire.topic) {
            ports[i].1.push(wire.topic.clone());
        }
    }
    for (ep, topics) in ports.into_iter().filter(|(_, t)| t.len() > 1) {
        errs.push(WiringError::ConflictingTopics {
            step: ep.step.clone(),
            port: ep.port.clone(),
            topics,
        });
    }
}

/// G15: no wire from an `on_request` step into a `realtime` step.
fn check_modes(config: &PipelineConfig, errs: &mut Vec<WiringError>) {
    let mut mode: HashMap<&str, Mode> = HashMap::new();
    for step in &config.steps {
        mode.entry(&step.name).or_insert(step.mode);
    }
    let mut reported = HashSet::new();
    for wire in &config.wires {
        let (from, to) = (wire.from.step.as_str(), wire.to.step.as_str());
        if mode.get(from) == Some(&Mode::OnRequest)
            && mode.get(to) == Some(&Mode::Realtime)
            && reported.insert((from, to))
        {
            errs.push(WiringError::OnRequestFeedsRealtime {
                from_step: from.into(),
                to_step: to.into(),
            });
        }
    }
}

/// G14: steps (config order, each once) that no `[[output]]` depends on via
/// wires or `after`.
fn unused_steps(config: &PipelineConfig) -> Vec<WiringWarning> {
    let mut pred: HashMap<&str, Vec<&str>> = HashMap::new();
    for w in &config.wires {
        pred.entry(&w.to.step).or_default().push(&w.from.step);
    }
    for s in &config.steps {
        for dep in &s.after {
            pred.entry(&s.name).or_default().push(dep);
        }
    }
    let mut used = HashSet::new();
    let mut stack: Vec<&str> = config.outputs.iter().map(|o| o.from.step.as_str()).collect();
    while let Some(n) = stack.pop() {
        if used.insert(n) {
            stack.extend(pred.get(n).into_iter().flatten().copied());
        }
    }
    let mut seen = HashSet::new();
    config
        .steps
        .iter()
        .filter(|s| seen.insert(s.name.as_str()) && !used.contains(s.name.as_str()))
        .map(|s| WiringWarning::UnusedStep { step: s.name.clone() })
        .collect()
}

fn check_outputs(config: &PipelineConfig, steps: &StepTable, errs: &mut Vec<WiringError>) {
    let mut names = HashSet::new();
    for out in &config.outputs {
        if !names.insert(out.name.as_str()) {
            errs.push(WiringError::DuplicateOutput { name: out.name.clone() });
        }
        steps.resolve(&out.from, Direction::Output, Ref::Output { name: out.name.clone() }, errs);
    }
}

fn check_after(config: &PipelineConfig, steps: &StepTable, errs: &mut Vec<WiringError>) {
    for step in &config.steps {
        for dep in step.after.iter().filter(|dep| !steps.contains(dep)) {
            errs.push(WiringError::UnknownStep {
                step: dep.clone(),
                at: Ref::After { step: step.name.clone() },
            });
        }
    }
}

/// Each module's input names, and output names, must be unique (one error per name).
fn check_module_ports(modules: &[ModuleSpec], errs: &mut Vec<WiringError>) {
    for module in modules {
        for ports in [&module.inputs, &module.outputs] {
            let mut seen = HashSet::new();
            let mut reported = HashSet::new();
            for p in ports {
                if !seen.insert(p.port.as_str()) && reported.insert(p.port.as_str()) {
                    errs.push(WiringError::DuplicatePort {
                        module: module.name.clone(),
                        port: p.port.clone(),
                    });
                }
            }
        }
    }
}

fn check_unconnected_inputs(steps: &StepTable, wired: &HashSet<(&str, &str)>, errs: &mut Vec<WiringError>) {
    for (name, spec) in steps.with_spec() {
        for input in &spec.inputs {
            if !wired.contains(&(name, input.port.as_str())) {
                errs.push(WiringError::UnconnectedInput {
                    step: name.to_string(),
                    port: input.port.clone(),
                });
            }
        }
    }
}

/// One `Cycle` per strongly connected component that contains a cycle, steps in
/// config order. Edges: wire from-step -> to-step and `after` dep -> step,
/// between known steps only. Quadratic in the number of steps, which is small.
fn find_cycles(config: &PipelineConfig, steps: &StepTable) -> Vec<WiringError> {
    let mut succ: HashMap<&str, HashSet<&str>> = HashMap::new();
    let edges = config
        .wires
        .iter()
        .map(|w| (w.from.step.as_str(), w.to.step.as_str()))
        .chain(config.steps.iter().flat_map(|s| s.after.iter().map(|dep| (dep.as_str(), s.name.as_str()))));
    for (a, b) in edges {
        if steps.contains(a) && steps.contains(b) {
            succ.entry(a).or_default().insert(b);
        }
    }

    // Steps reachable from `start` by one or more edges.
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
    let reachable: HashMap<&str, HashSet<&str>> = steps.order.iter().map(|n| (*n, reach(n))).collect();

    let mut assigned = HashSet::new();
    let mut errs = Vec::new();
    for &a in &steps.order {
        if assigned.contains(a) || !reachable[a].contains(a) {
            continue;
        }
        let component: Vec<&str> = steps
            .order
            .iter()
            .copied()
            .filter(|b| reachable[a].contains(b) && reachable[b].contains(a))
            .collect();
        assigned.extend(component.iter().copied());
        errs.push(WiringError::Cycle {
            steps: component.iter().map(|s| s.to_string()).collect(),
        });
    }
    errs
}
