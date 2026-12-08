//! The request state machine.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::pipeline::{Pipeline, PipelineError, StepDef};
use crate::types::{Action, Event, Mode, Outcome, RunRequest, StepState, StepStatus};

/// Where one step of one request is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Needed but waiting for predecessors.
    Waiting,
    /// Commanded at `commanded_at` (the step's own `timeout_ms` counts from
    /// here); `since` starts there too and moves to the first STARTED, for
    /// the logged duration.
    Running { commanded_at: u64, since: u64, started: bool },
    Done,
    Skipped,
}

impl Phase {
    /// Settled phases unblock successors and need nothing more.
    fn is_settled(self) -> bool {
        matches!(self, Phase::Done | Phase::Skipped)
    }
}

/// One request in flight.
#[derive(Debug)]
struct Request {
    /// Acceptance order, used to time requests out in a stable order.
    seq: u64,
    /// Index into `Scheduler::pipelines`.
    pipeline: usize,
    /// Absolute time at which the request times out.
    deadline_at: u64,
    params: Vec<(String, String)>,
    /// step name -> phase, for every step of the pipeline.
    phases: HashMap<String, Phase>,
}

impl Request {
    /// All predecessors settled. (The pipeline is validated, so every
    /// dependency has a phase; a missing one would count as settled.)
    fn deps_settled(&self, step: &StepDef) -> bool {
        step.deps
            .iter()
            .all(|d| self.phases.get(d).is_none_or(|p| p.is_settled()))
    }

    fn is_complete(&self) -> bool {
        self.phases.values().all(|p| p.is_settled())
    }

    /// Absolute time at which a running step runs out of its own timeout_ms.
    fn step_deadline(&self, step: &StepDef) -> Option<u64> {
        match (self.phases.get(&step.name), step.opts.timeout_ms) {
            (Some(Phase::Running { commanded_at, .. }), Some(t)) => Some(commanded_at.saturating_add(t)),
            _ => None,
        }
    }

    /// Earliest of the request deadline and every running step's deadline.
    fn next_deadline(&self, pipeline: &Pipeline) -> u64 {
        pipeline
            .steps
            .iter()
            .filter_map(|s| self.step_deadline(s))
            .fold(self.deadline_at, u64::min)
    }
}

/// The scheduler state: the pipelines plus every request in flight.
/// Finished requests are dropped, so late statuses for them are ignored.
#[derive(Debug)]
pub struct Scheduler {
    pipelines: Vec<Pipeline>,
    requests: HashMap<String, Request>,
    /// Number of requests accepted so far; ids are `r<n>`.
    accepted: u64,
}

impl Scheduler {
    /// Build a scheduler over several pipelines; invalid definitions are
    /// refused with every error found.
    pub fn new(pipelines: Vec<Pipeline>) -> Result<Self, Vec<PipelineError>> {
        let mut errors = Vec::new();
        let mut seen = BTreeSet::new();
        let mut reported = BTreeSet::new();
        // step name -> pipelines using it (first definition of each pipeline name only)
        let mut users: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for p in &pipelines {
            if !seen.insert(p.name.as_str()) {
                if reported.insert(p.name.as_str()) {
                    errors.push(PipelineError::DuplicatePipeline { pipeline: p.name.clone() });
                }
                continue;
            }
            errors.extend(p.validate());
            let names: BTreeSet<&str> = p.steps.iter().map(|s| s.name.as_str()).collect();
            for n in names {
                users.entry(n).or_default().push(p.name.as_str());
            }
        }
        for (step, ps) in users {
            if ps.len() > 1 {
                errors.push(PipelineError::StepNameShared {
                    step: step.to_string(),
                    pipelines: ps.iter().map(|p| p.to_string()).collect(),
                });
            }
        }
        if !errors.is_empty() {
            return Err(errors);
        }
        Ok(Scheduler {
            pipelines,
            requests: HashMap::new(),
            accepted: 0,
        })
    }

    /// Earliest absolute deadline (same clock as `now_ms`) among requests in
    /// flight, counting each running step's own `timeout_ms`, so the outer
    /// layer knows when to send the next [`Event::Tick`]; None if nothing is
    /// in flight. Re-read after every `handle`.
    pub fn next_deadline(&self) -> Option<u64> {
        self.requests
            .values()
            .map(|r| r.next_deadline(&self.pipelines[r.pipeline]))
            .min()
    }

    /// Handle one event at time `now_ms`; returns the actions to perform, in order.
    ///
    /// Deadlines are checked first (D30): every request whose deadline (or a
    /// running step's deadline) is `<= now_ms` times out before the event is
    /// applied, so a status arriving at or after it is ignored.
    pub fn handle(&mut self, event: Event, now_ms: u64) -> Vec<Action> {
        let mut out = Vec::new();
        self.expire(now_ms, &mut out);
        match event {
            Event::Run(req) => self.on_run(req, now_ms, &mut out),
            Event::Status(st) => self.on_status(st, now_ms, &mut out),
            Event::Tick => {}
        }
        out
    }

    fn on_run(&mut self, req: RunRequest, now: u64, out: &mut Vec<Action>) {
        let Some(pi) = self.pipelines.iter().position(|p| p.name == req.pipeline) else {
            out.push(Action::Rejected { reason: format!("unknown pipeline '{}'", req.pipeline) });
            return;
        };
        let pipeline = &self.pipelines[pi];
        let needed = match pipeline.needed(&req.outputs) {
            Ok(n) => n,
            Err(reason) => {
                out.push(Action::Rejected { reason });
                return;
            }
        };
        if let Some(key) = pipeline.undeclared_param(req.params.iter().map(|(k, _)| k.as_str())) {
            out.push(Action::Rejected {
                reason: format!("param '{key}' is not declared by any step of pipeline '{}'", pipeline.name),
            });
            return;
        }
        self.accepted += 1;
        let id = format!("r{}", self.accepted);
        out.push(Action::Accepted { request_id: id.clone() });
        let deadline_ms = if req.deadline_ms == 0 { pipeline.timeout_ms } else { req.deadline_ms };
        let request = Request {
            seq: self.accepted,
            pipeline: pi,
            deadline_at: now.saturating_add(deadline_ms),
            params: req.params,
            phases: Self::initial_phases(pipeline, &id, &needed, out),
        };
        self.requests.insert(id.clone(), request);
        self.advance(&id, now, out);
    }

    /// Needed steps start Waiting; the rest are SKIPPED and logged as such.
    fn initial_phases(
        pipeline: &Pipeline,
        id: &str,
        needed: &BTreeSet<String>,
        out: &mut Vec<Action>,
    ) -> HashMap<String, Phase> {
        let mut phases = HashMap::new();
        for s in &pipeline.steps {
            let phase = if needed.contains(&s.name) {
                Phase::Waiting
            } else {
                out.push(Action::log(id, &s.name, StepState::Skipped, 0));
                Phase::Skipped
            };
            phases.insert(s.name.clone(), phase);
        }
        phases
    }

    /// Statuses only matter for a running step of a request in flight;
    /// anything else (unknown request/step, duplicates, late replies) is ignored.
    fn on_status(&mut self, st: StepStatus, now: u64, out: &mut Vec<Action>) {
        let Some(phase) = self
            .requests
            .get_mut(&st.request_id)
            .and_then(|r| r.phases.get_mut(&st.step))
        else {
            return;
        };
        let Phase::Running { commanded_at, since, started } = *phase else {
            return;
        };
        let elapsed = now.saturating_sub(since);
        match st.state {
            StepState::Started if !started => {
                *phase = Phase::Running { commanded_at, since: now, started: true };
                out.push(Action::log(&st.request_id, &st.step, StepState::Started, 0));
            }
            StepState::Done => {
                *phase = Phase::Done;
                // The detail lists what the module skipped (empty when nothing).
                out.push(Action::log_detail(&st.request_id, &st.step, StepState::Done, elapsed, st.detail));
                self.advance(&st.request_id, now, out);
            }
            // Decision (a): a module-reported FAILED or TIMEOUT (D30) ends the
            // request at once; every step not yet commanded is SKIPPED.
            StepState::Failed | StepState::Timeout => {
                let what = if st.state == StepState::Failed { "failed" } else { "timed out" };
                out.push(Action::log_detail(&st.request_id, &st.step, st.state, elapsed, st.detail));
                self.skip_waiting(&st.request_id, &st.step, what, out);
                self.finish(st.request_id, Outcome::Failed, out);
            }
            // Duplicate STARTED; SKIPPED is the scheduler's to decide, not a module's.
            StepState::Started | StepState::Skipped => {}
        }
    }

    /// After `step` failed (or timed out, per `what`): log every step not yet
    /// commanded as SKIPPED, in declaration order. Steps downstream of `step`
    /// get `upstream <step> <what>`, the others `request failed`. Running
    /// steps get no record.
    fn skip_waiting(&self, id: &str, step: &str, what: &str, out: &mut Vec<Action>) {
        let req = &self.requests[id];
        let pipeline = &self.pipelines[req.pipeline];
        let downstream = pipeline.downstream(step);
        for s in &pipeline.steps {
            if req.phases[&s.name] != Phase::Waiting {
                continue;
            }
            let detail = if downstream.contains(&s.name) {
                format!("upstream {step} {what}")
            } else {
                "request failed".to_string()
            };
            out.push(Action::log_detail(id, &s.name, StepState::Skipped, 0, detail));
        }
    }

    /// Command every waiting step whose predecessors are all settled;
    /// finish the request once every step is settled.
    fn advance(&mut self, id: &str, now: u64, out: &mut Vec<Action>) {
        let Some(req) = self.requests.get_mut(id) else {
            return;
        };
        let time_left = req.deadline_at.saturating_sub(now);
        for s in &self.pipelines[req.pipeline].steps {
            if req.phases[&s.name] == Phase::Waiting && req.deps_settled(s) {
                let timeout_ms = s.opts.timeout_ms.map_or(time_left, |t| t.min(time_left));
                req.phases.insert(
                    s.name.clone(),
                    Phase::Running { commanded_at: now, since: now, started: false },
                );
                out.push(Action::Command {
                    request_id: id.to_string(),
                    step: s.name.clone(),
                    mode: Mode::Once,
                    params: req.params.clone(),
                    timeout_ms,
                });
            }
        }
        if req.is_complete() {
            self.finish(id.to_string(), Outcome::Completed, out);
        }
    }

    /// Drop the request (later statuses for it are ignored) and announce how it ended.
    fn finish(&mut self, request_id: String, outcome: Outcome, out: &mut Vec<Action>) {
        self.requests.remove(&request_id);
        out.push(Action::Finished { request_id, outcome });
    }

    /// Time out every request whose deadline, or a running step's deadline,
    /// has passed (in acceptance order).
    fn expire(&mut self, now: u64, out: &mut Vec<Action>) {
        let mut expired: Vec<(u64, String)> = self
            .requests
            .iter()
            .filter(|(_, r)| now >= r.next_deadline(&self.pipelines[r.pipeline]))
            .map(|(id, r)| (r.seq, id.clone()))
            .collect();
        expired.sort();
        for (_, id) in expired {
            self.time_out(id, now, out);
        }
    }

    /// Decision (b): log every running step TIMEOUT and every step never
    /// commanded SKIPPED (declaration order), then finish `TimedOut`.
    /// A step past its own timeout_ms counts from its command; other running
    /// steps from their first STARTED.
    fn time_out(&mut self, id: String, now: u64, out: &mut Vec<Action>) {
        let req = &self.requests[&id];
        for s in &self.pipelines[req.pipeline].steps {
            match req.phases[&s.name] {
                Phase::Running { commanded_at, since, .. } => {
                    let from = match req.step_deadline(s) {
                        Some(d) if now >= d => commanded_at,
                        _ => since,
                    };
                    out.push(Action::log(&id, &s.name, StepState::Timeout, now.saturating_sub(from)));
                }
                Phase::Waiting => out.push(Action::log_detail(
                    &id,
                    &s.name,
                    StepState::Skipped,
                    0,
                    "request timed out".to_string(),
                )),
                Phase::Done | Phase::Skipped => {}
            }
        }
        self.finish(id, Outcome::TimedOut, out);
    }
}
