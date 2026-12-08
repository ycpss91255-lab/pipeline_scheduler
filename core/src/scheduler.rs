//! The request state machine.

use std::collections::{BTreeSet, HashMap};

use crate::pipeline::{Pipeline, StepDef};
use crate::types::{Action, Event, Mode, Outcome, RunRequest, StepState, StepStatus};

/// Where one step of one request is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Needed but waiting for predecessors.
    Waiting,
    /// Commanded; `since` = command time, reset on STARTED.
    Running { since: u64 },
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
    /// All predecessors settled. Unknown step names count as settled.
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
    pub fn new(pipeline: Pipeline) -> Self {
        Scheduler {
            pipeline,
            requests: HashMap::new(),
        }
    }

    /// Handle one event at time `now_ms`; returns the actions to perform, in order.
    ///
    /// The event is applied first, then deadlines are checked, so a DONE
    /// arriving exactly at the deadline still counts.
    pub fn handle(&mut self, event: Event, now_ms: u64) -> Vec<Action> {
        let mut out = Vec::new();
        match event {
            Event::Run(req) => self.on_run(req, now_ms, &mut out),
            Event::Status(st) => self.on_status(st, now_ms, &mut out),
            Event::Tick => {}
        }
        self.expire(now_ms, &mut out);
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
        let phases = self.initial_phases(&id, &needed, out);
        self.requests.insert(
            id.clone(),
            Request {
                deadline_at: req.deadline_ms.map(|d| now.saturating_add(d)),
                phases,
            },
        );
        self.advance(&id, now, out);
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
        let Phase::Running { since } = *phase else {
            return;
        };
        match st.state {
            StepState::Started => {
                *phase = Phase::Running { since: now };
                out.push(Action::log(&st.request_id, &st.step, StepState::Started, 0));
            }
            StepState::Done => {
                *phase = Phase::Done;
                out.push(Action::log(&st.request_id, &st.step, StepState::Done, now - since));
                self.advance(&st.request_id, now, out);
            }
            // FAILED handling is not specified yet (see report to lead).
            StepState::Failed | StepState::Skipped | StepState::Timeout => {}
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
                req.phases.insert(s.name.clone(), Phase::Running { since: now });
                out.push(Action::Command {
                    request_id: id.to_string(),
                    step: s.name.clone(),
                    mode: Mode::Once,
                });
            }
        }
        if req.is_complete() {
            self.requests.remove(id);
            out.push(Action::Finished {
                request_id: id.to_string(),
                outcome: Outcome::Completed,
            });
        }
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
            let req = self.requests.remove(&id).expect("listed as expired");
            for s in &self.pipeline.steps {
                let duration = match req.phases[&s.name] {
                    Phase::Running { since } => now - since,
                    Phase::Waiting => 0,
                    Phase::Done | Phase::Skipped => continue,
                };
                out.push(Action::log(&id, &s.name, StepState::Timeout, duration));
            }
            out.push(Action::Finished {
                request_id: id,
                outcome: Outcome::TimedOut,
            });
        }
    }
}
