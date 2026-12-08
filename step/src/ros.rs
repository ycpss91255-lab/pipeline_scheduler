//! rclrs layer of the integration package: a node built from the
//! ros_node-rs template adds a [`StepNode`] and routes its ports through
//! it to be directed by the scheduler (doc/contract.md, 整合套件).
//!
//! ```ignore
//! let step = StepNode::new(&node)?;                      // scheduler.* parameters
//! step.input::<Msg, _>("in", &input_topic, qos, |m: Msg| { /* store */ })?;
//! let out = step.output::<Msg>("out", &output_topic, qos)?; // names unique (G8)
//! step.on_command(move |req: StepRequest| {
//!     // ... run once, publish with out.publish(..) ...
//!     req.done();                                        // or req.failed("why")
//! });
//! step.on_continuous(
//!     |run: ContinuousStart| { /* process every input for run.request_id */ },
//!     |request_id: &str| { /* stop processing */ },
//! );
//! ```
//!
//! The pure logic lives in [`crate::command`] and [`crate::wiring`]; this
//! module only moves ROS messages in and out.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use rclrs::{
    log_error, IntoPrimitiveOptions, MandatoryParameter, Node, Publisher, QoSProfile,
    RclrsError, Subscription, QOS_PROFILE_DEFAULT,
};
use rclrs::rosidl_runtime_rs::Message;
use ros_env::diagnostic_msgs::msg::KeyValue;
use ros_env::pipeline_scheduler_msgs::msg::{StepCommand, StepStatus, Wiring, WiringEntry};

use crate::command::{Action, Command, Dispatcher, Outcome};
use crate::params::{scheduler_topics, PARAM_SCHEDULER_NODE, PARAM_STEP, PARAM_WIRING_ENABLED};
use crate::status::Status;
use crate::wiring::{Direction, Entry, PortTopics, WiringState};

/// Setting up the integration package failed (missing or invalid
/// parameter, or a publisher / subscription rcl refused); the message says
/// which.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepError(String);

impl fmt::Display for StepError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for StepError {}

impl From<String> for StepError {
    fn from(s: String) -> Self {
        Self(s)
    }
}

impl From<RclrsError> for StepError {
    fn from(e: RclrsError) -> Self {
        Self(e.to_string())
    }
}

impl From<crate::params::SchedulerNodeError> for StepError {
    fn from(e: crate::params::SchedulerNodeError) -> Self {
        Self(e.to_string())
    }
}
type Handler = Arc<dyn Fn(StepRequest) + Send + Sync>;
type StartHook = Arc<dyn Fn(ContinuousStart) + Send + Sync>;
type StopHook = Arc<dyn Fn(&str) + Send + Sync>;
/// Recreates a port's publisher / subscription on a new topic.
type Rebuild = Box<dyn FnMut(&Node, &str) -> Result<(), RclrsError> + Send>;

/// `~/step_command`: reliable, volatile, keep last 10 (contract 1.5).
fn command_qos() -> QoSProfile {
    QOS_PROFILE_DEFAULT.reliable().volatile().keep_last(10)
}

/// `~/step_status`: reliable, volatile, keep last 100 (contract 1.5).
fn status_qos() -> QoSProfile {
    QOS_PROFILE_DEFAULT.reliable().volatile().keep_last(100)
}

/// `~/wiring`: reliable, transient local, keep last 1 (contract 1.5).
fn wiring_qos() -> QoSProfile {
    QOS_PROFILE_DEFAULT.reliable().transient_local().keep_last(1)
}

/// The integration package on one node. Keep it alive while the node spins:
/// it holds the scheduler subscriptions and the ports made through it.
pub struct StepNode {
    shared: Arc<Shared>,
    _command_sub: Subscription<StepCommand>,
    _wiring_sub: Subscription<Wiring>,
}

struct Shared {
    node: Node,
    step: String,
    status_pub: Publisher<StepStatus>,
    dispatcher: Mutex<Dispatcher>,
    handler: Mutex<Option<Handler>>,
    continuous: Mutex<Option<(StartHook, StopHook)>>,
    ports: Mutex<Ports>,
    _params: (
        MandatoryParameter<Arc<str>>,
        MandatoryParameter<Arc<str>>,
        MandatoryParameter<bool>,
    ),
}

/// Layers 1–3 of every port, the last announcement and the port rebuilders.
struct Ports {
    step: String,
    enabled: bool,
    base: PortTopics,
    table: Vec<Entry>,
    state: WiringState,
    rebuild: HashMap<(Direction, String), Rebuild>,
}

impl StepNode {
    /// Reads `scheduler.step`, `scheduler.node` and `scheduler.wiring.enabled`
    /// (mandatory: a missing one is an error naming it), subscribes
    /// `<scheduler.node>/step_command` and `<scheduler.node>/wiring`, and
    /// publishes on `<scheduler.node>/step_status`.
    pub fn new(node: &Node) -> Result<Self, StepError> {
        let step_param = mandatory::<Arc<str>>(node, PARAM_STEP)?;
        let sched_param = mandatory::<Arc<str>>(node, PARAM_SCHEDULER_NODE)?;
        let enabled_param = mandatory::<bool>(node, PARAM_WIRING_ENABLED)?;
        let step = step_param.get().to_string();
        let enabled = enabled_param.get();
        let topics = scheduler_topics(&sched_param.get())?;

        let status_pub = node
            .create_publisher::<StepStatus>(topics.step_status.as_str().qos(status_qos()))?;
        let shared = Arc::new(Shared {
            node: Arc::clone(node),
            step: step.clone(),
            status_pub,
            dispatcher: Mutex::new(Dispatcher::new(&step)),
            handler: Mutex::new(None),
            continuous: Mutex::new(None),
            ports: Mutex::new(Ports {
                step: step.clone(),
                enabled,
                base: PortTopics::default(),
                table: Vec::new(),
                state: WiringState::new(&step, enabled, PortTopics::default()),
                rebuild: HashMap::new(),
            }),
            _params: (step_param, sched_param, enabled_param),
        });

        let weak = Arc::downgrade(&shared);
        let command_sub = node.create_subscription(
            topics.step_command.as_str().qos(command_qos()),
            move |msg: StepCommand| {
                if let Some(shared) = weak.upgrade() {
                    shared.on_command(msg);
                }
            },
        )?;
        let weak = Arc::downgrade(&shared);
        let wiring_sub = node.create_subscription(
            topics.wiring.as_str().qos(wiring_qos()),
            move |msg: Wiring| {
                if let Some(shared) = weak.upgrade() {
                    shared.on_wiring(msg);
                }
            },
        )?;
        Ok(Self {
            shared,
            _command_sub: command_sub,
            _wiring_sub: wiring_sub,
        })
    }

    /// The node's step name (`scheduler.step`).
    pub fn step(&self) -> &str {
        &self.shared.step
    }

    /// Input port `port`: subscribes `topic` (the layers 1–3 result, e.g.
    /// the `topics.input.<port>` parameter) or the topic a Wiring
    /// announcement gives it, and resubscribes when an announcement moves it.
    pub fn input<T, F>(&self, port: &str, topic: &str, qos: QoSProfile, callback: F) -> Result<(), StepError>
    where
        T: Message,
        F: Fn(T) + Send + Sync + 'static,
    {
        let callback = Arc::new(callback);
        let mut sub: Option<Subscription<T>> = None;
        let rebuild: Rebuild = Box::new(move |node: &Node, topic: &str| {
            drop(sub.take()); // leave the old topic first
            let cb = Arc::clone(&callback);
            sub = Some(node.create_subscription(topic.qos(qos), move |m: T| cb(m))?);
            Ok(())
        });
        self.shared.add_port(Direction::Input, port, topic, rebuild)
    }

    /// Output port `port`: publishes on `topic` (layers 1–3) or the topic a
    /// Wiring announcement gives it; the returned handle follows a move.
    pub fn output<T: Message>(&self, port: &str, topic: &str, qos: QoSProfile) -> Result<OutputPort<T>, StepError> {
        let slot: Arc<Mutex<Option<Publisher<T>>>> = Arc::new(Mutex::new(None));
        let target = Arc::clone(&slot);
        let rebuild: Rebuild = Box::new(move |node: &Node, topic: &str| {
            let publisher = node.create_publisher::<T>(topic.qos(qos))?;
            *target.lock().unwrap() = Some(publisher);
            Ok(())
        });
        self.shared.add_port(Direction::Output, port, topic, rebuild)?;
        Ok(OutputPort { slot })
    }

    /// Called for every ONCE command of this step. STARTED is already sent;
    /// the node ends the request with [`StepRequest::done`] /
    /// [`StepRequest::failed`] / [`StepRequest::timeout`], now or later.
    pub fn on_command<F>(&self, handler: F)
    where
        F: Fn(StepRequest) + Send + Sync + 'static,
    {
        *self.shared.handler.lock().unwrap() = Some(Arc::new(handler));
    }

    /// CONTINUOUS mode hooks. `start` runs after STARTED is sent: the node
    /// keeps processing (e.g. every input as it arrives) for that request
    /// until `stop(request_id)`. `stop` runs before DONE is sent, on STOP or
    /// when a new CONTINUOUS replaces the run (`stop(old)`, then
    /// `start(new)`). Errors while running continuously are not reported as
    /// a status: the node logs them and keeps going.
    pub fn on_continuous<S, P>(&self, start: S, stop: P)
    where
        S: Fn(ContinuousStart) + Send + Sync + 'static,
        P: Fn(&str) + Send + Sync + 'static,
    {
        *self.shared.continuous.lock().unwrap() = Some((Arc::new(start), Arc::new(stop)));
    }
}

/// The start of CONTINUOUS mode for this step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContinuousStart {
    /// The request that started it (G6).
    pub request_id: String,
    /// `StepCommand.params` (from `Run.params`), unchanged.
    pub params: Vec<(String, String)>,
}

/// Publisher of an output port; follows Wiring moves.
pub struct OutputPort<T: Message> {
    slot: Arc<Mutex<Option<Publisher<T>>>>,
}

impl<T: Message> OutputPort<T> {
    /// Publish `msg` on the port's current topic.
    pub fn publish(&self, msg: T) -> Result<(), RclrsError> {
        let publisher = self.slot.lock().unwrap().clone();
        match publisher {
            Some(p) => p.publish(msg),
            // add_port creates the publisher before the handle is returned.
            None => unreachable!("output port without publisher"),
        }
    }
}

/// One ONCE request for this step. End it with `done`, `failed` or
/// `timeout`; dropping it without one reports FAILED `dropped without result`.
pub struct StepRequest {
    shared: Weak<Shared>,
    request_id: String,
    params: Vec<(String, String)>,
    finished: bool,
}

impl StepRequest {
    /// The request id (from the scheduler).
    pub fn request_id(&self) -> &str {
        &self.request_id
    }

    /// `StepCommand.params` (from `Run.params`), unchanged.
    pub fn params(&self) -> &[(String, String)] {
        &self.params
    }

    /// Report DONE.
    pub fn done(mut self) {
        self.finish(Outcome::Done);
    }

    /// Report FAILED with `reason`.
    pub fn failed(mut self, reason: &str) {
        self.finish(Outcome::Failed(reason.to_string()));
    }

    /// Report TIMEOUT with `reason` (module-side time limit).
    pub fn timeout(mut self, reason: &str) {
        self.finish(Outcome::Timeout(reason.to_string()));
    }

    fn finish(&mut self, outcome: Outcome) {
        self.finished = true;
        if let Some(shared) = self.shared.upgrade() {
            let now = shared.now();
            let status = shared.dispatcher.lock().unwrap().finish(&self.request_id, outcome, now);
            if let Some(status) = status {
                shared.publish(status);
            }
        }
    }
}

impl Drop for StepRequest {
    fn drop(&mut self) {
        if !self.finished {
            self.finish(Outcome::Failed("dropped without result".to_string()));
        }
    }
}

impl Shared {
    fn now(&self) -> Duration {
        let nsec = self.node.get_clock().now().nsec;
        Duration::from_nanos(u64::try_from(nsec).unwrap_or(0))
    }

    fn publish(&self, status: Status) {
        if let Err(e) = self.status_pub.publish(StepStatus::from(status)) {
            log_error!(self.node.logger(), "step_status: publish failed: {e}");
        }
    }

    fn on_command(self: &Arc<Self>, msg: StepCommand) {
        let cmd = Command::from(msg);
        let now = self.now();
        // The dispatcher lock is not held while node code runs: a handler
        // may finish its request at once.
        let (previous, handled) = {
            let mut d = self.dispatcher.lock().unwrap();
            let previous = d.continuous_request().map(str::to_string);
            (previous, d.on_command(cmd, now))
        };
        let hooks = self.continuous.lock().unwrap().clone();
        if let (Action::StartContinuous { .. } | Action::Stop, Some(old)) = (&handled.action, &previous) {
            if let Some((_, stop)) = &hooks {
                stop(old);
            }
        }
        for status in handled.statuses {
            self.publish(status);
        }
        match handled.action {
            Action::RunOnce { request_id, params } => {
                let request = StepRequest {
                    shared: Arc::downgrade(self),
                    request_id,
                    params,
                    finished: false,
                };
                let handler = self.handler.lock().unwrap().clone();
                match handler {
                    Some(h) => h(request),
                    None => drop(request),
                }
            }
            Action::StartContinuous { request_id, params } => {
                if let Some((start, _)) = &hooks {
                    start(ContinuousStart { request_id, params });
                }
            }
            Action::Ignore | Action::Invalid(_) | Action::Stop => {}
        }
    }

    fn on_wiring(&self, msg: Wiring) {
        let table: Vec<Entry> = msg.entries.into_iter().map(Entry::from).collect();
        let mut ports = self.ports.lock().unwrap();
        let changes = ports.state.apply(&table);
        ports.table = table;
        for c in changes {
            if let Err(e) = ports.rebuild_port(&self.node, c.direction, &c.port, &c.topic) {
                log_error!(self.node.logger(), "wiring: {e}");
            }
        }
    }

    /// Register a port with its layers 1–3 topic, and create it on its
    /// current topic (the last announcement applies to it too).
    fn add_port(&self, dir: Direction, port: &str, topic: &str, rebuild: Rebuild) -> Result<(), StepError> {
        let mut ports = self.ports.lock().unwrap();
        // Port names are unique across both sides (G8).
        let taken = [
            (&ports.base.inputs, "an input"),
            (&ports.base.outputs, "an output"),
        ]
        .into_iter()
        .find(|(side, _)| side.contains_key(port));
        if let Some((_, what)) = taken {
            return Err(StepError(format!(
                "port '{port}' is already registered as {what}: port names must be unique across inputs and outputs (G8)"
            )));
        }
        let side = match dir {
            Direction::Input => &mut ports.base.inputs,
            Direction::Output => &mut ports.base.outputs,
        };
        side.insert(port.to_string(), topic.to_string());
        let mut state = WiringState::new(&ports.step, ports.enabled, ports.base.clone());
        state.apply(&ports.table);
        let current = match dir {
            Direction::Input => &state.topics().inputs,
            Direction::Output => &state.topics().outputs,
        }[port]
            .clone();
        ports.state = state;
        ports.rebuild.insert((dir, port.to_string()), rebuild);
        ports.rebuild_port(&self.node, dir, port, &current)?;
        Ok(())
    }
}

impl Ports {
    fn rebuild_port(&mut self, node: &Node, dir: Direction, port: &str, topic: &str) -> Result<(), String> {
        let rebuild = self
            .rebuild
            .get_mut(&(dir, port.to_string()))
            .ok_or_else(|| format!("{dir:?} port '{port}' is not registered"))?;
        rebuild(node, topic).map_err(|e| format!("{dir:?} port '{port}' on '{topic}': {e}"))
    }
}

// Message conversions, also usable by a node that drives the pure logic
// (crate::command / status / wiring) without StepNode.

impl From<StepCommand> for Command {
    fn from(msg: StepCommand) -> Self {
        Command {
            request_id: msg.request_id,
            step: msg.step,
            mode: msg.mode,
            params: msg.params.into_iter().map(|KeyValue { key, value }| (key, value)).collect(),
        }
    }
}

impl From<Status> for StepStatus {
    fn from(status: Status) -> Self {
        let (sec, nanosec) = status.stamp_parts();
        let mut msg = StepStatus::default();
        msg.request_id = status.request_id;
        msg.step = status.step;
        msg.state = status.state.code();
        msg.detail = status.detail;
        msg.duration_ms = status.duration_ms;
        msg.stamp.sec = sec;
        msg.stamp.nanosec = nanosec;
        msg
    }
}

impl From<WiringEntry> for Entry {
    fn from(e: WiringEntry) -> Self {
        Entry { step: e.step, port: e.port, topic: e.topic }
    }
}

/// Declares the mandatory parameter `name`; the error names it.
fn mandatory<T: rclrs::ParameterVariant + 'static>(
    node: &Node,
    name: &str,
) -> Result<MandatoryParameter<T>, StepError> {
    node.declare_parameter::<T>(name)
        .mandatory()
        .map_err(|e| StepError(format!("parameter '{name}': {e}")))
}
