//! The request state machine.

use std::collections::{BTreeSet, HashMap};

use crate::pipeline::{Pipeline, PipelineError, StepDef};
use crate::types::{Action, Event, Mode, Outcome, RunRequest, StepState, StepStatus};

/// Where one step of one request is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Needed but waiting for predecessors.
    Waiting,
    /// Commanded; `since` = command time, reset on the first STARTED.
    Running { since: u64, started: bool },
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
    /// Absolute fake-clock time at which the request times out.
    deadline_at: Option<u64>,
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

    fn is_expired(&self, now: u64) -> bool {
        self.deadline_at.is_some_and(|d| now >= d)
    }
}

/// The scheduler state: the pipeline plus every request in flight.
/// Finished requests are dropped, so late statuses for them are ignored.
#[derive(Debug)]
pub struct Scheduler {
    pipeline: Pipeline,
    requests: HashMap<String, Request>,
}

impl Scheduler {
    /// Build a scheduler; an invalid pipeline is refused with every error found.
    pub fn new(pipeline: Pipeline) -> Result<Self, Vec<PipelineError>> {
        pipeline.validate()?;
        Ok(Scheduler {
            pipeline,
            requests: HashMap::new(),
        })
    }

    /// Earliest absolute deadline (same clock as `now_ms`) among requests in
    /// flight, so the outer layer knows when to send the next [`Event::Tick`];
    /// None if no request in flight has a deadline. Re-read after every `handle`.
    pub fn next_deadline(&self) -> Option<u64> {
        self.requests.values().filter_map(|r| r.deadline_at).min()
    }

    /// Handle one event at time `now_ms`; returns the actions to perform, in order.
    ///
    /// Deadlines are checked first (D30): every request whose deadline is
    /// `<= now_ms` times out before the event is applied, so a status arriving
    /// at or after its request's deadline is ignored.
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
        let request = Request {
            deadline_at: req.deadline_ms.map(|d| now.saturating_add(d)),
            phases: self.initial_phases(&id, &needed, out),
        };
        // A deadline already passed on arrival (e.g. Some(0)) times out at
        // once: no step is ever commanded.
        let expired = request.is_expired(now);
        self.requests.insert(id.clone(), request);
        if expired {
            self.time_out(id, now, out);
        } else {
            self.advance(&id, now, out);
        }
    }

    /// Needed steps start Waiting; the rest are SKIPPED and logged as such.
    fn initial_phases(
        &self,
        id: &str,
        needed: &BTreeSet<String>,
        out: &mut Vec<Action>,
    ) -> HashMap<String, Phase> {
        let mut phases = HashMap::new();
        for s in &self.pipeline.steps {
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
        let Phase::Running { since, started } = *phase else {
            return;
        };
        let elapsed = now.saturating_sub(since);
        match st.state {
            StepState::Started if !started => {
                *phase = Phase::Running { since: now, started: true };
                out.push(Action::log(&st.request_id, &st.step, StepState::Started, 0));
            }
            StepState::Done => {
                *phase = Phase::Done;
                out.push(Action::log(&st.request_id, &st.step, StepState::Done, elapsed));
                self.advance(&st.request_id, now, out);
            }
            // Lead's interim rule (spec gap): a module-reported FAILED or
            // TIMEOUT (D30, module-managed) fails the whole request at once;
            // downstream steps are neither commanded nor logged.
            StepState::Failed | StepState::Timeout => {
                out.push(Action::log_detail(
                    &st.request_id,
                    &st.step,
                    st.state,
                    elapsed,
                    st.detail,
                ));
                self.finish(st.request_id, Outcome::Failed, out);
            }
            // Duplicate STARTED; SKIPPED is the scheduler's to decide, not a module's.
            StepState::Started | StepState::Skipped => {}
        }
    }

    /// Command every waiting step whose predecessors are all settled;
    /// finish the request once every step is settled.
    fn advance(&mut self, id: &str, now: u64, out: &mut Vec<Action>) {
        let Some(req) = self.requests.get_mut(id) else {
            return;
        };
        for s in &self.pipeline.steps {
            if req.phases[&s.name] == Phase::Waiting && req.deps_settled(s) {
                req.phases.insert(s.name.clone(), Phase::Running { since: now, started: false });
                out.push(Action::Command {
                    request_id: id.to_string(),
                    step: s.name.clone(),
                    mode: Mode::Once,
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

    /// End every request whose deadline has passed (in request_id order):
    /// each unsettled step is logged TIMEOUT, then the request finishes.
    fn expire(&mut self, now: u64, out: &mut Vec<Action>) {
        let mut expired: Vec<String> = self
            .requests
            .iter()
            .filter(|(_, r)| r.is_expired(now))
            .map(|(id, _)| id.clone())
            .collect();
        expired.sort();
        for id in expired {
            self.time_out(id, now, out);
        }
    }

    /// Log every unsettled step of request `id` as TIMEOUT, then finish it.
    fn time_out(&mut self, id: String, now: u64, out: &mut Vec<Action>) {
        let req = &self.requests[&id];
        for s in &self.pipeline.steps {
            let duration = match req.phases[&s.name] {
                Phase::Running { since, .. } => now.saturating_sub(since),
                // never commanded
                Phase::Waiting => 0,
                Phase::Done | Phase::Skipped => continue,
            };
            out.push(Action::log(&id, &s.name, StepState::Timeout, duration));
        }
        self.finish(id, Outcome::TimedOut, out);
    }
}
