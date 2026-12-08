//! Input pairing (doc/contract.md 5.3). Data travels between modules on
//! their own topics (D44) and ROS does not order two topics, so a step's
//! ONCE command may arrive before or after its inputs. The buffer keeps the
//! inputs per port and runs a ONCE once every port has one:
//! - paired port: keyed by the request_id the node reads from the message
//!   (the package does not know data types, D2). At most `capacity`
//!   request_ids per port (`scheduler.input_buffer`); past that the oldest
//!   is dropped. A later input for the same request replaces the earlier
//!   one. The input is consumed when its ONCE runs.
//! - latest port (external input, no request_id): the newest message, not
//!   consumed, used by every ONCE.
//!
//! A ONCE waits at most its `timeout_ms`; when that passes first it is
//! [`Missing`]. `timeout_ms = 0` does not wait. An input arriving at the
//! deadline is too late. Time is passed in (`Duration` since the clock's
//! epoch), so tests use a fake clock.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::time::Duration;

use crate::params::PARAM_INPUT_BUFFER;

/// How an input port is matched to a ONCE request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputKind {
    /// Matched by request_id.
    Paired,
    /// External input: the newest message, whatever its request_id.
    Latest,
}

/// Every input of one ONCE request, by port name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ready<T> {
    pub request_id: String,
    pub inputs: BTreeMap<String, T>,
}

/// A ONCE request whose inputs did not all arrive in time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Missing {
    pub request_id: String,
    /// The ports still missing, in registration order.
    pub ports: Vec<String>,
}

impl Missing {
    /// `StepStatus.detail` for the FAILED report.
    pub fn detail(&self) -> String {
        let names: Vec<String> = self.ports.iter().map(|p| format!("'{p}'")).collect();
        let noun = if self.ports.len() == 1 { "input" } else { "inputs" };
        format!(
            "{noun} {} for request {} did not arrive",
            names.join(", "),
            self.request_id
        )
    }
}

/// What a ONCE command gets from the buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pairing<T> {
    /// Every input is there: run now.
    Ready(Ready<T>),
    /// Waiting for inputs until its deadline.
    Waiting,
    /// `timeout_ms = 0` and inputs are missing: fail now.
    Missing(Missing),
}

/// Invalid buffer setup or input.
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
    /// Oldest first; one entry per request_id.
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

    /// The input for `request_id`; a paired one is removed.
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
    deadline: Duration,
}

/// The inputs of one step and the ONCE requests waiting for them.
#[derive(Debug, Clone)]
pub struct InputBuffer<T> {
    capacity: usize,
    ports: Vec<Port<T>>,
    waiting: Vec<Waiter>,
    /// Requests already past their deadline when an input arrived, with
    /// what was missing then; reported by the next [`Self::expire`].
    due: Vec<(Duration, Missing)>,
}

impl<T: Clone> InputBuffer<T> {
    /// `capacity` = request_ids kept per paired port (`scheduler.input_buffer`, > 0).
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

    /// Register input port `port`.
    pub fn add_port(&mut self, port: &str, kind: InputKind) -> Result<(), InputError> {
        if self.ports.iter().any(|p| p.name == port) {
            return Err(InputError(format!("input port '{port}' is already registered")));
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

    /// An input arrived on `port` at `now` (`request_id` is ignored on a
    /// latest port). Returns the waiting ONCE requests it completes, in
    /// arrival order. The deadline is checked first: requests due at `now`
    /// are not completed by this input, they are left for [`Self::expire`].
    pub fn on_data(&mut self, port: &str, request_id: &str, value: T, now: Duration) -> Result<Vec<Ready<T>>, InputError> {
        if !self.ports.iter().any(|p| p.name == port) {
            return Err(InputError(format!("no input port '{port}'")));
        }
        let due = self.take_due(now);
        self.due.extend(due);
        let capacity = self.capacity;
        let p = self.ports.iter_mut().find(|p| p.name == port).expect("checked above");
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
            if self.complete(&w.request_id) {
                let w = self.waiting.remove(i);
                ready.push(self.take(&w.request_id));
            } else {
                i += 1;
            }
        }
        Ok(ready)
    }

    /// A ONCE command for `request_id` at `now`, allowed `timeout_ms`.
    pub fn on_once(&mut self, request_id: &str, timeout_ms: u32, now: Duration) -> Pairing<T> {
        if self.complete(request_id) {
            return Pairing::Ready(self.take(request_id));
        }
        if timeout_ms == 0 {
            return Pairing::Missing(self.missing(request_id));
        }
        self.waiting.push(Waiter {
            request_id: request_id.to_string(),
            deadline: now + Duration::from_millis(u64::from(timeout_ms)),
        });
        Pairing::Waiting
    }

    /// Remove the requests whose deadline is at or before `now`; each is
    /// reported once, in arrival order.
    pub fn expire(&mut self, now: Duration) -> Vec<Missing> {
        let mut due = std::mem::take(&mut self.due);
        due.extend(self.take_due(now));
        due.into_iter().map(|(_, m)| m).collect()
    }

    /// Stop waiting for every waiting request (CONTINUOUS arrived); returns
    /// their request_ids in arrival order. Their inputs no longer complete
    /// them and they do not expire. Inputs already kept stay.
    pub fn cancel_waiting(&mut self) -> Vec<String> {
        self.waiting.drain(..).map(|w| w.request_id).collect()
    }

    /// The earliest deadline of a request not reported yet.
    pub fn next_deadline(&self) -> Option<Duration> {
        let waiting = self.waiting.iter().map(|w| w.deadline);
        waiting.chain(self.due.iter().map(|(d, _)| *d)).min()
    }

    /// Waiting requests, in arrival order.
    pub fn waiting(&self) -> Vec<&str> {
        self.waiting.iter().map(|w| w.request_id.as_str()).collect()
    }

    /// Remove the waiting requests due at `now`, with what they miss.
    fn take_due(&mut self, now: Duration) -> Vec<(Duration, Missing)> {
        let (due, keep): (Vec<Waiter>, Vec<Waiter>) =
            self.waiting.drain(..).partition(|w| w.deadline <= now);
        self.waiting = keep;
        due.into_iter()
            .map(|w| (w.deadline, self.missing(&w.request_id)))
            .collect()
    }

    fn complete(&self, request_id: &str) -> bool {
        self.ports.iter().all(|p| p.has(request_id))
    }

    fn take(&mut self, request_id: &str) -> Ready<T> {
        let inputs = self
            .ports
            .iter_mut()
            .filter_map(|p| p.take(request_id).map(|v| (p.name.clone(), v)))
            .collect();
        Ready {
            request_id: request_id.to_string(),
            inputs,
        }
    }

    fn missing(&self, request_id: &str) -> Missing {
        Missing {
            request_id: request_id.to_string(),
            ports: self
                .ports
                .iter()
                .filter(|p| !p.has(request_id))
                .map(|p| p.name.clone())
                .collect(),
        }
    }
}
