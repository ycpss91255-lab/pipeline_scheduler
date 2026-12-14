use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::time::Duration;

use crate::params::PARAM_INPUT_BUFFER;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputKind {
    Paired,
    Latest,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ready<T> {
    pub request_id: String,
    pub inputs: BTreeMap<String, T>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Missing {
    pub request_id: String,
    pub ports: Vec<String>,
}

impl Missing {
    pub fn detail(&self) -> String {
        let names: Vec<String> = self.ports.iter().map(|p| format!("'{p}'")).collect();
        let noun = if self.ports.len() == 1 {
            "input"
        } else {
            "inputs"
        };
        format!(
            "{noun} {} for request {} did not arrive",
            names.join(", "),
            self.request_id
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pairing<T> {
    Ready(Ready<T>),
    Waiting,
    Missing(Missing),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputError(String);

impl fmt::Display for InputError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for InputError {}

#[derive(Debug, Clone)]
enum Slot<T> {
    Paired(VecDeque<(String, T)>),
    Latest(Option<T>),
}

#[derive(Debug, Clone)]
struct Port<T> {
    name: String,
    slot: Slot<T>,
}

impl<T: Clone> Port<T> {
    fn has(&self, request_id: &str) -> bool {
        match &self.slot {
            Slot::Paired(q) => q.iter().any(|(r, _)| r == request_id),
            Slot::Latest(v) => v.is_some(),
        }
    }

    fn take(&mut self, request_id: &str) -> Option<T> {
        match &mut self.slot {
            Slot::Paired(q) => {
                let i = q.iter().position(|(r, _)| r == request_id)?;
                q.remove(i).map(|(_, v)| v)
            }
            Slot::Latest(v) => v.clone(),
        }
    }
}

#[derive(Debug, Clone)]
struct Waiter {
    request_id: String,
    skipped: Vec<String>,
    deadline: Duration,
}

#[derive(Debug, Clone)]
pub struct InputBuffer<T> {
    capacity: usize,
    ports: Vec<Port<T>>,
    waiting: Vec<Waiter>,
    due: Vec<(Duration, Missing)>,
}

impl<T: Clone> InputBuffer<T> {
    pub fn new(capacity: usize) -> Result<Self, InputError> {
        if capacity == 0 {
            return Err(InputError(format!(
                "parameter '{PARAM_INPUT_BUFFER}' must be greater than 0"
            )));
        }
        Ok(Self {
            capacity,
            ports: Vec::new(),
            waiting: Vec::new(),
            due: Vec::new(),
        })
    }

    pub fn add_port(&mut self, port: &str, kind: InputKind) -> Result<(), InputError> {
        if self.ports.iter().any(|p| p.name == port) {
            return Err(InputError(format!(
                "input port '{port}' is already registered"
            )));
        }
        let slot = match kind {
            InputKind::Paired => Slot::Paired(VecDeque::new()),
            InputKind::Latest => Slot::Latest(None),
        };
        self.ports.push(Port {
            name: port.to_string(),
            slot,
        });
        Ok(())
    }

    pub fn on_data(
        &mut self,
        port: &str,
        request_id: &str,
        value: T,
        now: Duration,
    ) -> Result<Vec<Ready<T>>, InputError> {
        if !self.ports.iter().any(|p| p.name == port) {
            return Err(InputError(format!("no input port '{port}'")));
        }
        let due = self.take_due(now);
        self.due.extend(due);
        let capacity = self.capacity;
        let p = self
            .ports
            .iter_mut()
            .find(|p| p.name == port)
            .expect("checked above");
        match &mut p.slot {
            Slot::Paired(q) => {
                if let Some(i) = q.iter().position(|(r, _)| r == request_id) {
                    q.remove(i);
                }
                q.push_back((request_id.to_string(), value));
                while q.len() > capacity {
                    q.pop_front();
                }
            }
            Slot::Latest(v) => *v = Some(value),
        }
        let mut ready = Vec::new();
        let mut i = 0;
        while i < self.waiting.len() {
            let w = &self.waiting[i];
            if self.complete(&w.request_id, &w.skipped) {
                let w = self.waiting.remove(i);
                ready.push(self.take(&w.request_id, &w.skipped));
            } else {
                i += 1;
            }
        }
        Ok(ready)
    }

    pub fn on_once(&mut self, request_id: &str, timeout_ms: u32, now: Duration) -> Pairing<T> {
        self.on_once_skipping(request_id, &[], timeout_ms, now)
    }

    pub fn on_once_skipping(
        &mut self,
        request_id: &str,
        skipped: &[String],
        timeout_ms: u32,
        now: Duration,
    ) -> Pairing<T> {
        if self.complete(request_id, skipped) {
            return Pairing::Ready(self.take(request_id, skipped));
        }
        if timeout_ms == 0 {
            return Pairing::Missing(self.missing(request_id, skipped));
        }
        self.waiting.push(Waiter {
            request_id: request_id.to_string(),
            skipped: skipped.to_vec(),
            deadline: now + Duration::from_millis(u64::from(timeout_ms)),
        });
        Pairing::Waiting
    }

    pub fn expire(&mut self, now: Duration) -> Vec<Missing> {
        let mut due = std::mem::take(&mut self.due);
        due.extend(self.take_due(now));
        due.into_iter().map(|(_, m)| m).collect()
    }

    pub fn cancel_waiting(&mut self) -> Vec<String> {
        self.waiting.drain(..).map(|w| w.request_id).collect()
    }

    pub fn next_deadline(&self) -> Option<Duration> {
        let waiting = self.waiting.iter().map(|w| w.deadline);
        waiting.chain(self.due.iter().map(|(d, _)| *d)).min()
    }

    pub fn waiting(&self) -> Vec<&str> {
        self.waiting.iter().map(|w| w.request_id.as_str()).collect()
    }

    fn take_due(&mut self, now: Duration) -> Vec<(Duration, Missing)> {
        let (due, keep): (Vec<Waiter>, Vec<Waiter>) =
            self.waiting.drain(..).partition(|w| w.deadline <= now);
        self.waiting = keep;
        due.into_iter()
            .map(|w| (w.deadline, self.missing(&w.request_id, &w.skipped)))
            .collect()
    }

    fn complete(&self, request_id: &str, skipped: &[String]) -> bool {
        self.ports
            .iter()
            .all(|p| skipped.contains(&p.name) || p.has(request_id))
    }

    fn take(&mut self, request_id: &str, skipped: &[String]) -> Ready<T> {
        let inputs = self
            .ports
            .iter_mut()
            .filter(|p| !skipped.contains(&p.name))
            .filter_map(|p| p.take(request_id).map(|v| (p.name.clone(), v)))
            .collect();
        Ready {
            request_id: request_id.to_string(),
            inputs,
        }
    }

    fn missing(&self, request_id: &str, skipped: &[String]) -> Missing {
        Missing {
            request_id: request_id.to_string(),
            ports: self
                .ports
                .iter()
                .filter(|p| !skipped.contains(&p.name) && !p.has(request_id))
                .map(|p| p.name.clone())
                .collect(),
        }
    }
}
