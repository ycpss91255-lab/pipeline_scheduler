//! Scheduling core (pure Rust, no ROS). See issue #1.
//!
//! The scheduler is a pure state machine: feed it `Event`s with the current
//! time (`now_ms`) and it returns the `Action`s to perform. It never reads a
//! clock and never touches data messages (D44).

use std::collections::{BTreeMap, BTreeSet, HashMap};

/// How a step is commanded. Only one-shot execution exists for now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Once,
}

/// State of one step of one request, as reported by modules or set by the scheduler.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepState {
    Started,
    Done,
    Failed,
    Skipped,
    Timeout,
}

/// How a request ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Completed,
    TimedOut,
}

/// One action-log entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogRecord {
    pub request_id: String,
    pub step: String,
    pub state: StepState,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRequest {
    pub request_id: String,
    /// Requested outputs; empty = run every step.
    pub outputs: Vec<String>,
    /// Total deadline counted from request arrival; None = no deadline.
    pub deadline_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepStatus {
    pub request_id: String,
    pub step: String,
    pub state: StepState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Run(RunRequest),
    Status(StepStatus),
    Tick,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Accepted { request_id: String },
    Rejected { request_id: String, reason: String },
    Command { request_id: String, step: String, mode: Mode },
    Log(LogRecord),
    Finished { request_id: String, outcome: Outcome },
}

#[derive(Debug, Clone)]
struct StepDef {
    name: String,
    deps: Vec<String>,
}

/// Static pipeline definition: steps (in declaration order) with their
/// predecessors, and named outputs mapped to the step producing them.
#[derive(Debug, Clone, Default)]
pub struct Pipeline {
    steps: Vec<StepDef>,
    outputs: BTreeMap<String, String>,
}

impl Pipeline {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn step(mut self, name: &str, deps: &[&str]) -> Self {
        self.steps.push(StepDef {
            name: name.to_string(),
            deps: deps.iter().map(|d| d.to_string()).collect(),
        });
        self
    }

    pub fn output(mut self, name: &str, step: &str) -> Self {
        self.outputs.insert(name.to_string(), step.to_string());
        self
    }

    fn deps_of(&self, step: &str) -> &[String] {
        self.steps
            .iter()
            .find(|s| s.name == step)
            .map(|s| s.deps.as_slice())
            .unwrap_or(&[])
    }

    /// Steps needed for `outputs` (the producing steps and all their ancestors).
    fn needed(&self, outputs: &[String]) -> Result<BTreeSet<String>, String> {
        if outputs.is_empty() {
            return Ok(self.steps.iter().map(|s| s.name.clone()).collect());
        }
        let mut needed = BTreeSet::new();
        let mut stack = Vec::new();
        for o in outputs {
            match self.outputs.get(o) {
                Some(step) => stack.push(step.clone()),
                None => return Err(format!("unknown output '{o}'")),
            }
        }
        while let Some(step) = stack.pop() {
            if needed.insert(step.clone()) {
                stack.extend(self.deps_of(&step).iter().cloned());
            }
        }
        Ok(needed)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Needed but waiting for predecessors.
    Waiting,
    /// Commanded; `since` = command time, updated on STARTED.
    Running { since: u64 },
    Done,
    Skipped,
}

#[derive(Debug)]
struct Request {
    deadline_at: Option<u64>,
    /// step name -> phase, for every step of the pipeline
    phases: HashMap<String, Phase>,
}

/// The scheduler state: the pipeline plus every request in flight.
/// Finished requests are dropped, so late statuses for them are ignored.
#[derive(Debug)]
pub struct Scheduler {
    pipeline: Pipeline,
    requests: HashMap<String, Request>,
}

impl Scheduler {
    pub fn new(pipeline: Pipeline) -> Self {
        Scheduler {
            pipeline,
            requests: HashMap::new(),
        }
    }

    /// Handle one event at time `now_ms`; returns the actions to perform, in order.
    pub fn handle(&mut self, event: Event, now_ms: u64) -> Vec<Action> {
        let mut out = Vec::new();
        match event {
            Event::Run(req) => self.on_run(req, now_ms, &mut out),
            Event::Status(st) => self.on_status(st, now_ms, &mut out),
            Event::Tick => {}
        }
        self.check_deadlines(now_ms, &mut out);
        out
    }

    fn on_run(&mut self, req: RunRequest, now: u64, out: &mut Vec<Action>) {
        let id = req.request_id;
        if self.requests.contains_key(&id) {
            out.push(Action::Rejected {
                reason: format!("request_id '{id}' is already in flight"),
                request_id: id,
            });
            return;
        }
        let needed = match self.pipeline.needed(&req.outputs) {
            Ok(n) => n,
            Err(reason) => {
                out.push(Action::Rejected { request_id: id, reason });
                return;
            }
        };
        out.push(Action::Accepted { request_id: id.clone() });
        let mut phases = HashMap::new();
        for s in &self.pipeline.steps {
            let phase = if needed.contains(&s.name) {
                Phase::Waiting
            } else {
                out.push(log(&id, &s.name, StepState::Skipped, 0));
                Phase::Skipped
            };
            phases.insert(s.name.clone(), phase);
        }
        self.requests.insert(
            id.clone(),
            Request {
                deadline_at: req.deadline_ms.map(|d| now.saturating_add(d)),
                phases,
            },
        );
        self.advance(&id, now, out);
    }

    fn on_status(&mut self, st: StepStatus, now: u64, out: &mut Vec<Action>) {
        let Some(req) = self.requests.get_mut(&st.request_id) else {
            return;
        };
        let Some(phase) = req.phases.get_mut(&st.step) else {
            return;
        };
        let Phase::Running { since } = *phase else {
            return;
        };
        match st.state {
            StepState::Started => {
                *phase = Phase::Running { since: now };
                out.push(log(&st.request_id, &st.step, StepState::Started, 0));
            }
            StepState::Done => {
                *phase = Phase::Done;
                out.push(log(&st.request_id, &st.step, StepState::Done, now - since));
                self.advance(&st.request_id, now, out);
            }
            // FAILED handling is not specified yet (see report to lead).
            _ => {}
        }
    }

    /// Command every waiting step whose predecessors are all done or skipped;
    /// finish the request once nothing is waiting or running.
    fn advance(&mut self, id: &str, now: u64, out: &mut Vec<Action>) {
        let Some(req) = self.requests.get_mut(id) else {
            return;
        };
        for s in &self.pipeline.steps {
            if req.phases[&s.name] != Phase::Waiting {
                continue;
            }
            let ready = s
                .deps
                .iter()
                .all(|d| matches!(req.phases.get(d), Some(Phase::Done | Phase::Skipped) | None));
            if ready {
                req.phases.insert(s.name.clone(), Phase::Running { since: now });
                out.push(Action::Command {
                    request_id: id.to_string(),
                    step: s.name.clone(),
                    mode: Mode::Once,
                });
            }
        }
        let all_done = req
            .phases
            .values()
            .all(|p| matches!(p, Phase::Done | Phase::Skipped));
        if all_done {
            self.requests.remove(id);
            out.push(Action::Finished {
                request_id: id.to_string(),
                outcome: Outcome::Completed,
            });
        }
    }

    fn check_deadlines(&mut self, now: u64, out: &mut Vec<Action>) {
        let mut expired: Vec<String> = self
            .requests
            .iter()
            .filter(|(_, r)| r.deadline_at.is_some_and(|d| now >= d))
            .map(|(id, _)| id.clone())
            .collect();
        expired.sort();
        for id in expired {
            let req = self.requests.remove(&id).expect("present");
            for s in &self.pipeline.steps {
                let duration = match req.phases[&s.name] {
                    Phase::Running { since } => now - since,
                    Phase::Waiting => 0,
                    Phase::Done | Phase::Skipped => continue,
                };
                out.push(log(&id, &s.name, StepState::Timeout, duration));
            }
            out.push(Action::Finished {
                request_id: id,
                outcome: Outcome::TimedOut,
            });
        }
    }
}

fn log(request_id: &str, step: &str, state: StepState, duration_ms: u64) -> Action {
    Action::Log(LogRecord {
        request_id: request_id.to_string(),
        step: step.to_string(),
        state,
        duration_ms,
    })
}
