use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::pipeline::{Pipeline, PipelineError, StepDef};
use crate::types::{Action, Event, Mode, Outcome, RunRequest, StepState, StepStatus};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Waiting,
    Running {
        commanded_at: u64,
        since: u64,
        started: bool,
    },
    Done,
    Skipped,
}

impl Phase {
    fn is_settled(self) -> bool {
        matches!(self, Phase::Done | Phase::Skipped)
    }
}

#[derive(Debug)]
struct Request {
    seq: u64,
    pipeline: usize,
    deadline_at: u64,
    params: Vec<(String, String)>,
    phases: HashMap<String, Phase>,
}

impl Request {
    fn deps_settled(&self, step: &StepDef) -> bool {
        step.deps
            .iter()
            .all(|d| self.phases.get(d).is_none_or(|p| p.is_settled()))
    }

    fn skipped_inputs(&self, step: &StepDef) -> Vec<String> {
        step.opts
            .inputs
            .iter()
            .filter(|(_, from)| self.phases.get(from) == Some(&Phase::Skipped))
            .map(|(port, _)| port.clone())
            .collect()
    }

    fn is_complete(&self) -> bool {
        self.phases.values().all(|p| p.is_settled())
    }

    fn step_deadline(&self, step: &StepDef) -> Option<u64> {
        match (self.phases.get(&step.name), step.opts.timeout_ms) {
            (Some(Phase::Running { commanded_at, .. }), Some(t)) => {
                Some(commanded_at.saturating_add(t))
            }
            _ => None,
        }
    }

    fn next_deadline(&self, pipeline: &Pipeline) -> u64 {
        pipeline
            .steps
            .iter()
            .filter_map(|s| self.step_deadline(s))
            .fold(self.deadline_at, u64::min)
    }
}

const CONTINUOUS_RETRY_MS: u64 = 1000;

#[derive(Debug)]
struct ContinuousStep {
    name: String,
    since: u64,
    retry_at: Option<u64>,
    resends: u64,
}

#[derive(Debug)]
pub struct Scheduler {
    pipelines: Vec<Pipeline>,
    requests: HashMap<String, Request>,
    session: String,
    accepted: u64,
    continuous: Vec<ContinuousStep>,
}

impl Scheduler {
    pub fn new(pipelines: Vec<Pipeline>, session: &str) -> Result<Self, Vec<PipelineError>> {
        let mut errors = Vec::new();
        let mut seen = BTreeSet::new();
        let mut reported = BTreeSet::new();
        let mut users: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for p in &pipelines {
            if !seen.insert(p.name.as_str()) {
                if reported.insert(p.name.as_str()) {
                    errors.push(PipelineError::DuplicatePipeline {
                        pipeline: p.name.clone(),
                    });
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
            session: session.to_owned(),
            accepted: 0,
            continuous: Vec::new(),
        })
    }

    pub fn next_deadline(&self) -> Option<u64> {
        self.requests
            .values()
            .map(|r| r.next_deadline(&self.pipelines[r.pipeline]))
            .chain(self.continuous.iter().filter_map(|s| s.retry_at))
            .min()
    }

    pub fn handle(&mut self, event: Event, now_ms: u64) -> Vec<Action> {
        let mut out = Vec::new();
        self.expire(now_ms, &mut out);
        match event {
            Event::Run(req) => self.on_run(req, now_ms, &mut out),
            Event::Status(st) => self.on_status(st, now_ms, &mut out),
            Event::Tick => self.retry_continuous(now_ms, &mut out),
            Event::Startup => self.on_startup(now_ms, &mut out),
            Event::Shutdown => self.on_shutdown(&mut out),
        }
        out
    }

    fn on_startup(&mut self, now: u64, out: &mut Vec<Action>) {
        for s in self
            .pipelines
            .iter()
            .flat_map(|p| &p.steps)
            .filter(|s| s.opts.realtime)
        {
            self.continuous.push(ContinuousStep {
                name: s.name.clone(),
                since: now,
                retry_at: now.checked_add(CONTINUOUS_RETRY_MS),
                resends: 0,
            });
            out.push(Self::lifecycle(&s.name, Mode::Continuous));
        }
    }

    fn retry_continuous(&mut self, now: u64, out: &mut Vec<Action>) {
        for step in &mut self.continuous {
            if step.retry_at.is_some_and(|at| now >= at) {
                out.push(Self::lifecycle(&step.name, Mode::Continuous));
                step.resends += 1;
                if step.resends % 10 == 0 {
                    out.push(Action::WarnContinuousRetry {
                        step: step.name.clone(),
                        resends: step.resends,
                    });
                }
                step.retry_at = now.checked_add(CONTINUOUS_RETRY_MS);
            }
        }
    }

    fn on_shutdown(&mut self, out: &mut Vec<Action>) {
        for step in &mut self.continuous {
            step.retry_at = None;
            out.push(Self::lifecycle(&step.name, Mode::Stop));
        }
    }

    fn lifecycle(step: &str, mode: Mode) -> Action {
        Action::Command {
            request_id: format!("continuous-{step}"),
            step: step.to_string(),
            mode,
            params: Vec::new(),
            timeout_ms: 0,
            skipped_inputs: Vec::new(),
        }
    }

    fn on_continuous_status(&mut self, st: StepStatus, now: u64, out: &mut Vec<Action>) {
        let Some(step) = self.continuous.iter_mut().find(|s| {
            s.name == st.step && st.request_id.strip_prefix("continuous-") == Some(s.name.as_str())
        }) else {
            return;
        };
        let detail = if step.retry_at.take().is_some() {
            if st.state == StepState::Started {
                step.since = now;
            }
            if st.detail.is_empty() {
                format!("resends={}", step.resends)
            } else {
                format!("resends={}; {}", step.resends, st.detail)
            }
        } else if st.state == StepState::Done {
            st.detail
        } else {
            return;
        };
        out.push(Action::log_detail(
            &st.request_id,
            &st.step,
            st.state,
            now.saturating_sub(step.since),
            detail,
        ));
    }

    fn on_run(&mut self, req: RunRequest, now: u64, out: &mut Vec<Action>) {
        let Some(pi) = self.pipelines.iter().position(|p| p.name == req.pipeline) else {
            out.push(Action::Rejected {
                reason: format!("unknown pipeline '{}'", req.pipeline),
            });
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
                reason: format!(
                    "param '{key}' is not declared by any step of pipeline '{}'",
                    pipeline.name
                ),
            });
            return;
        }
        let selected = pipeline.selected_branch(&req.params);
        let skipped = match &selected {
            Ok(branch) => pipeline.skipped_steps(&needed, *branch),
            Err(_) => BTreeSet::new(),
        };
        if let Ok(Some(branch)) = selected {
            if let Some(output) = pipeline.output_outside_branch(&req.outputs, branch) {
                out.push(Action::Rejected {
                    reason: format!(
                        "output '{output}' is not in selected branch '{branch}' of pipeline '{}'",
                        pipeline.name
                    ),
                });
                return;
            }
            if let Some(output) = pipeline.output_always_skipped(&req.outputs, &skipped) {
                out.push(Action::Rejected {
                    reason: format!(
                        "output '{output}' is always skipped when branch '{branch}' is selected in pipeline '{}'",
                        pipeline.name
                    ),
                });
                return;
            }
        }
        self.accepted += 1;
        let id = format!("{}-r{}", self.session, self.accepted);
        out.push(Action::Accepted {
            request_id: id.clone(),
        });
        if let Err(reason) = selected {
            for s in pipeline.steps.iter().filter(|s| !s.opts.realtime) {
                out.push(Action::log_detail(
                    &id,
                    &s.name,
                    StepState::Skipped,
                    0,
                    reason.clone(),
                ));
            }
            out.push(Action::Finished {
                request_id: id,
                outcome: Outcome::Failed,
            });
            return;
        }
        let deadline_ms = if req.deadline_ms == 0 {
            pipeline.timeout_ms
        } else {
            req.deadline_ms
        };
        let phases = Self::initial_phases(pipeline, &id, &skipped, out);
        let request = Request {
            seq: self.accepted,
            pipeline: pi,
            deadline_at: now.saturating_add(deadline_ms),
            params: req.params,
            phases,
        };
        self.requests.insert(id.clone(), request);
        self.advance(&id, now, out);
    }

    fn initial_phases(
        pipeline: &Pipeline,
        id: &str,
        skipped: &BTreeSet<String>,
        out: &mut Vec<Action>,
    ) -> HashMap<String, Phase> {
        let mut phases = HashMap::new();
        for s in pipeline.steps.iter().filter(|s| !s.opts.realtime) {
            let phase = if skipped.contains(&s.name) {
                out.push(Action::log(id, &s.name, StepState::Skipped, 0));
                Phase::Skipped
            } else {
                Phase::Waiting
            };
            phases.insert(s.name.clone(), phase);
        }
        phases
    }

    fn on_status(&mut self, st: StepStatus, now: u64, out: &mut Vec<Action>) {
        if !self.requests.contains_key(&st.request_id) {
            self.on_continuous_status(st, now, out);
            return;
        }
        let Some(phase) = self
            .requests
            .get_mut(&st.request_id)
            .and_then(|r| r.phases.get_mut(&st.step))
        else {
            return;
        };
        let Phase::Running {
            commanded_at,
            since,
            started,
        } = *phase
        else {
            return;
        };
        let elapsed = now.saturating_sub(since);
        match st.state {
            StepState::Started if !started => {
                *phase = Phase::Running {
                    commanded_at,
                    since: now,
                    started: true,
                };
                out.push(Action::log(&st.request_id, &st.step, StepState::Started, 0));
            }
            StepState::Done => {
                *phase = Phase::Done;
                out.push(Action::log_detail(
                    &st.request_id,
                    &st.step,
                    StepState::Done,
                    elapsed,
                    st.detail,
                ));
                self.advance(&st.request_id, now, out);
            }
            StepState::Failed | StepState::Timeout => {
                let what = if st.state == StepState::Failed {
                    "failed"
                } else {
                    "timed out"
                };
                out.push(Action::log_detail(
                    &st.request_id,
                    &st.step,
                    st.state,
                    elapsed,
                    st.detail,
                ));
                self.skip_waiting(&st.request_id, &st.step, what, out);
                self.finish(st.request_id, Outcome::Failed, out);
            }
            StepState::Started | StepState::Skipped => {}
        }
    }

    fn skip_waiting(&self, id: &str, step: &str, what: &str, out: &mut Vec<Action>) {
        let req = &self.requests[id];
        let pipeline = &self.pipelines[req.pipeline];
        let downstream = pipeline.downstream(step);
        for s in &pipeline.steps {
            if req.phases.get(&s.name) != Some(&Phase::Waiting) {
                continue;
            }
            let detail = if downstream.contains(&s.name) {
                format!("upstream {step} {what}")
            } else {
                "request failed".to_string()
            };
            out.push(Action::log_detail(
                id,
                &s.name,
                StepState::Skipped,
                0,
                detail,
            ));
        }
    }

    fn advance(&mut self, id: &str, now: u64, out: &mut Vec<Action>) {
        let Some(req) = self.requests.get_mut(id) else {
            return;
        };
        let time_left = req.deadline_at.saturating_sub(now);
        for s in &self.pipelines[req.pipeline].steps {
            if req.phases.get(&s.name) == Some(&Phase::Waiting) && req.deps_settled(s) {
                let timeout_ms = s.opts.timeout_ms.map_or(time_left, |t| t.min(time_left));
                req.phases.insert(
                    s.name.clone(),
                    Phase::Running {
                        commanded_at: now,
                        since: now,
                        started: false,
                    },
                );
                out.push(Action::Command {
                    request_id: id.to_string(),
                    step: s.name.clone(),
                    mode: Mode::Once,
                    params: req.params.clone(),
                    timeout_ms,
                    skipped_inputs: req.skipped_inputs(s),
                });
            }
        }
        if req.is_complete() {
            self.finish(id.to_string(), Outcome::Completed, out);
        }
    }

    fn finish(&mut self, request_id: String, outcome: Outcome, out: &mut Vec<Action>) {
        self.requests.remove(&request_id);
        out.push(Action::Finished {
            request_id,
            outcome,
        });
    }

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

    fn time_out(&mut self, id: String, now: u64, out: &mut Vec<Action>) {
        let req = &self.requests[&id];
        for s in &self.pipelines[req.pipeline].steps {
            match req.phases.get(&s.name).copied() {
                Some(Phase::Running {
                    commanded_at,
                    since,
                    ..
                }) => {
                    let from = match req.step_deadline(s) {
                        Some(d) if now >= d => commanded_at,
                        _ => since,
                    };
                    out.push(Action::log(
                        &id,
                        &s.name,
                        StepState::Timeout,
                        now.saturating_sub(from),
                    ));
                }
                Some(Phase::Waiting) => out.push(Action::log_detail(
                    &id,
                    &s.name,
                    StepState::Skipped,
                    0,
                    "request timed out".to_string(),
                )),
                Some(Phase::Done | Phase::Skipped) | None => {}
            }
        }
        self.finish(id, Outcome::TimedOut, out);
    }
}
