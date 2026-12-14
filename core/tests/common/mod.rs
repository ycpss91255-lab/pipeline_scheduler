#![allow(dead_code)]

use std::collections::HashMap;

use pipeline_scheduler_core::{
    Action, Event, LogRecord, Mode, Outcome, Pipeline, RunRequest, Scheduler, StepState, StepStatus,
};

pub const P: &str = "p";
pub const DEFAULT_TIMEOUT: u64 = 100_000;

pub fn run(outputs: &[&str], deadline_ms: u64) -> Event {
    run_on(P, outputs, deadline_ms, &[])
}

pub fn run_on(
    pipeline: &str,
    outputs: &[&str],
    deadline_ms: u64,
    params: &[(&str, &str)],
) -> Event {
    Event::Run(RunRequest {
        pipeline: pipeline.to_string(),
        outputs: outputs.iter().map(|s| s.to_string()).collect(),
        deadline_ms,
        params: kv(params),
    })
}

pub fn kv(params: &[(&str, &str)]) -> Vec<(String, String)> {
    params
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

pub fn status(request_id: &str, step: &str, state: StepState) -> Event {
    Event::Status(StepStatus {
        request_id: request_id.to_string(),
        step: step.to_string(),
        state,
        detail: String::new(),
    })
}

pub fn failed(request_id: &str, step: &str, detail: &str) -> Event {
    Event::Status(StepStatus {
        request_id: request_id.to_string(),
        step: step.to_string(),
        state: StepState::Failed,
        detail: detail.to_string(),
    })
}

pub fn scheduler(pipeline: Pipeline) -> Scheduler {
    Scheduler::new(vec![pipeline]).expect("valid pipeline")
}

pub fn chain_pipeline() -> Pipeline {
    Pipeline::new(P, DEFAULT_TIMEOUT)
        .step("a", &[])
        .step("b", &["a"])
}

pub fn fork_pipeline() -> Pipeline {
    Pipeline::new(P, DEFAULT_TIMEOUT)
        .step("src", &[])
        .step("seg_a", &["src"])
        .step("seg_b", &["src"])
        .step("cmp", &["seg_a", "seg_b"])
        .step("depth", &["seg_a"])
        .output("2d", "cmp")
        .output("3d", "depth")
}

pub struct Harness {
    pub sched: Scheduler,
    pub now: u64,
    scripts: HashMap<String, Option<u64>>,
    req_scripts: HashMap<(String, String), Option<u64>>,
    pending: Vec<(u64, u64, Event)>,
    seq: u64,
    pub actions: Vec<(u64, Action)>,
}

impl Harness {
    pub fn new(pipeline: Pipeline) -> Self {
        Self::with(scheduler(pipeline))
    }

    pub fn with(sched: Scheduler) -> Self {
        Harness {
            sched,
            now: 0,
            scripts: HashMap::new(),
            req_scripts: HashMap::new(),
            pending: Vec::new(),
            seq: 0,
            actions: Vec::new(),
        }
    }

    pub fn script(mut self, step: &str, delay: Option<u64>) -> Self {
        self.scripts.insert(step.to_string(), delay);
        self
    }

    pub fn script_for(mut self, request_id: &str, step: &str, delay: Option<u64>) -> Self {
        self.req_scripts
            .insert((request_id.to_string(), step.to_string()), delay);
        self
    }

    pub fn send(&mut self, event: Event) -> Vec<Action> {
        let start = self.actions.len();
        self.deliver(event);
        self.drain_until(self.now);
        self.actions[start..]
            .iter()
            .map(|(_, a)| a.clone())
            .collect()
    }

    pub fn advance_to(&mut self, t: u64) -> Vec<Action> {
        assert!(t >= self.now, "fake clock must not go backwards");
        let start = self.actions.len();
        self.drain_until(t);
        self.now = t;
        self.deliver(Event::Tick);
        self.drain_until(t);
        self.actions[start..]
            .iter()
            .map(|(_, a)| a.clone())
            .collect()
    }

    fn drain_until(&mut self, t: u64) {
        loop {
            let next = self
                .pending
                .iter()
                .enumerate()
                .filter(|(_, (at, _, _))| *at <= t)
                .min_by_key(|(_, (at, seq, _))| (*at, *seq))
                .map(|(i, _)| i);
            let Some(i) = next else { break };
            let (at, _, ev) = self.pending.remove(i);
            self.now = at;
            self.deliver(ev);
        }
    }

    fn deliver(&mut self, event: Event) {
        let out = self.sched.handle(event, self.now);
        for a in out {
            if let Action::Command {
                request_id,
                step,
                mode,
                ..
            } = &a
            {
                assert_eq!(*mode, Mode::Once);
                self.schedule(self.now, status(request_id, step, StepState::Started));
                let delay = self
                    .req_scripts
                    .get(&(request_id.clone(), step.clone()))
                    .or_else(|| self.scripts.get(step))
                    .copied()
                    .unwrap_or(Some(0));
                if let Some(d) = delay {
                    self.schedule(self.now + d, status(request_id, step, StepState::Done));
                }
            }
            self.actions.push((self.now, a));
        }
    }

    fn schedule(&mut self, at: u64, event: Event) {
        self.seq += 1;
        self.pending.push((at, self.seq, event));
    }

    pub fn commands(&self, request_id: &str) -> Vec<String> {
        commands_in(self.actions.iter().map(|(_, a)| a), request_id)
    }

    pub fn log(&self, request_id: &str) -> Vec<LogRecord> {
        self.actions
            .iter()
            .filter_map(|(_, a)| match a {
                Action::Log(r) if r.request_id == request_id => Some(r.clone()),
                _ => None,
            })
            .collect()
    }

    pub fn finished(&self, request_id: &str) -> Vec<Outcome> {
        self.actions
            .iter()
            .filter_map(|(_, a)| match a {
                Action::Finished {
                    request_id: r,
                    outcome,
                } if r == request_id => Some(outcome.clone()),
                _ => None,
            })
            .collect()
    }

    pub fn command_count(&self, request_id: &str, step: &str) -> usize {
        self.commands(request_id)
            .iter()
            .filter(|s| *s == step)
            .count()
    }
}

pub fn commands_in<'a>(
    actions: impl IntoIterator<Item = &'a Action>,
    request_id: &str,
) -> Vec<String> {
    actions
        .into_iter()
        .filter_map(|a| match a {
            Action::Command {
                request_id: r,
                step,
                ..
            } if r == request_id => Some(step.clone()),
            _ => None,
        })
        .collect()
}

pub fn rec(request_id: &str, step: &str, state: StepState, duration_ms: u64) -> LogRecord {
    LogRecord {
        request_id: request_id.to_string(),
        step: step.to_string(),
        state,
        duration_ms,
        detail: String::new(),
    }
}

pub fn accepted_id(out: &[Action]) -> String {
    let ids: Vec<_> = out
        .iter()
        .filter_map(|a| match a {
            Action::Accepted { request_id } => Some(request_id.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(ids.len(), 1, "exactly one Accepted: {out:?}");
    ids[0].clone()
}

pub fn rejections(out: &[Action]) -> Vec<String> {
    out.iter()
        .filter_map(|a| match a {
            Action::Rejected { reason } => Some(reason.clone()),
            _ => None,
        })
        .collect()
}

pub fn logs_in(out: &[Action]) -> Vec<LogRecord> {
    out.iter()
        .filter_map(|a| match a {
            Action::Log(r) => Some(r.clone()),
            _ => None,
        })
        .collect()
}

pub fn finished_in(out: &[Action], request_id: &str) -> Vec<Outcome> {
    out.iter()
        .filter_map(|a| match a {
            Action::Finished {
                request_id: r,
                outcome,
            } if r == request_id => Some(*outcome),
            _ => None,
        })
        .collect()
}

pub fn rec_detail(
    request_id: &str,
    step: &str,
    state: StepState,
    duration_ms: u64,
    detail: &str,
) -> LogRecord {
    LogRecord {
        detail: detail.to_string(),
        ..rec(request_id, step, state, duration_ms)
    }
}

pub fn skipped_after(request_id: &str, step: &str, upstream: &str) -> LogRecord {
    rec_detail(
        request_id,
        step,
        StepState::Skipped,
        0,
        &format!("upstream {upstream} failed"),
    )
}
