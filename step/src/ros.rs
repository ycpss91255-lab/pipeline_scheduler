//! rclrs layer of the integration package: a node built from the
//! ros_node-rs template adds a [`StepNode`] and routes its ports through
//! it to be directed by the scheduler (doc/contract.md, 整合套件).
//!
//! ```ignore
//! let step = StepNode::new(&node)?;                      // scheduler.* parameters
//! // inputs paired by request_id (the node reads it from the message) ...
//! step.paired_input::<Msg, _, _>("in", &input_topic, qos, |m: &Msg| m.request_id.clone(), |_m: Msg| {})?;
//! // ... or external (newest message, no request_id)
//! step.latest_input::<Prompt, _>("prompt", &prompt_topic, qos, |_p: Prompt| {})?;
//! let out = step.output::<Msg>("out", &output_topic, qos)?; // names unique (G8)
//! step.on_command(move |req: StepRequest| {
//!     let msg: Arc<Msg> = req.input("in").unwrap();      // called once all inputs are there
//!     // ... run once, publish with out.publish(..) ...
//!     req.done();                     // or req.done_with("skipped: x") / req.failed("why")
//! });
//! step.on_continuous(
//!     |run: ContinuousStart| { /* process every input for run.request_id */ },
//!     |request_id: &str| { /* stop processing */ },
//! );
//! ```
//!
//! The pure logic lives in [`crate::command`] and [`crate::wiring`]; this
//! module only moves ROS messages in and out.

use std::any::Any;
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use rclrs::{
    log_error, IntoPrimitiveOptions, MandatoryParameter, Node, Publisher, QoSProfile,
    RclrsError, Subscription, Timer, QOS_PROFILE_DEFAULT,
};
use rclrs::rosidl_runtime_rs::Message;
use ros_env::diagnostic_msgs::msg::KeyValue;
use ros_env::pipeline_scheduler_msgs::msg::{StepCommand, StepStatus, Wiring, WiringEntry};

use crate::command::{Action, Command, Dispatcher, Mode, Outcome, SWITCHED_TO_CONTINUOUS};
use crate::inputs::{InputBuffer, InputKind, Missing, Pairing, Ready};
use crate::params::{
    scheduler_topics, PARAM_INPUT_BUFFER, PARAM_SCHEDULER_NODE, PARAM_STEP, PARAM_WIRING_ENABLED,
};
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
/// An input message kept for pairing (its type is known only to the node).
type AnyInput = Arc<dyn Any + Send + Sync>;

/// How often waiting ONCE requests are checked against their deadline.
const EXPIRE_PERIOD: Duration = Duration::from_millis(10);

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
    _expire_timer: Timer,
}

struct Shared {
    node: Node,
    step: String,
    scheduler_node: String,
    wiring_enabled: bool,
    input_buffer: usize,
    status_pub: Publisher<StepStatus>,
    dispatcher: Mutex<Dispatcher>,
    handler: Mutex<Option<Handler>>,
    continuous: Mutex<Option<(StartHook, StopHook)>>,
    ports: Mutex<Ports>,
    /// Inputs kept for pairing and the ONCE requests waiting for them.
    kept: Mutex<Kept>,
    _params: (
        MandatoryParameter<Arc<str>>,
        MandatoryParameter<Arc<str>>,
        MandatoryParameter<bool>,
        MandatoryParameter<i64>,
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
    /// Reads `scheduler.step`, `scheduler.node`, `scheduler.wiring.enabled`
    /// and `scheduler.input_buffer` (mandatory: a missing or invalid one is
    /// an error naming it), subscribes
    /// `<scheduler.node>/step_command` and `<scheduler.node>/wiring`, and
    /// publishes on `<scheduler.node>/step_status`.
    pub fn new(node: &Node) -> Result<Self, StepError> {
        let step_param = mandatory::<Arc<str>>(node, PARAM_STEP)?;
        let sched_param = mandatory::<Arc<str>>(node, PARAM_SCHEDULER_NODE)?;
        let enabled_param = mandatory::<bool>(node, PARAM_WIRING_ENABLED)?;
        let buffer_param = mandatory::<i64>(node, PARAM_INPUT_BUFFER)?;
        let step = step_param.get().to_string();
        let enabled = enabled_param.get();
        let scheduler_node = sched_param.get().to_string();
        let topics = scheduler_topics(&scheduler_node)?;
        let capacity = usize::try_from(buffer_param.get()).unwrap_or(0);
        let inputs = InputBuffer::new(capacity).map_err(|e| StepError(e.to_string()))?;

        let status_pub = node
            .create_publisher::<StepStatus>(topics.step_status.as_str().qos(status_qos()))?;
        let shared = Arc::new(Shared {
            node: Arc::clone(node),
            step: step.clone(),
            scheduler_node,
            wiring_enabled: enabled,
            input_buffer: capacity,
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
            kept: Mutex::new(Kept { buffer: inputs, params: Vec::new() }),
            _params: (step_param, sched_param, enabled_param, buffer_param),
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
        let weak = Arc::downgrade(&shared);
        let expire_timer = node.create_timer_repeating(EXPIRE_PERIOD, move || {
            if let Some(shared) = weak.upgrade() {
                shared.expire_inputs();
            }
        })?;
        Ok(Self {
            shared,
            _command_sub: command_sub,
            _wiring_sub: wiring_sub,
            _expire_timer: expire_timer,
        })
    }

    /// The node's step name (`scheduler.step`).
    pub fn step(&self) -> &str {
        &self.shared.step
    }

    pub fn scheduler_node(&self) -> &str {
        &self.shared.scheduler_node
    }

    pub fn wiring_enabled(&self) -> bool {
        self.shared.wiring_enabled
    }

    pub fn input_buffer(&self) -> usize {
        self.shared.input_buffer
    }

    /// Input port `port` that the package does not pair: a ONCE does not
    /// wait for it and [`StepRequest::input`] does not have it; the node
    /// keeps what it needs from `callback`. Subscribes `topic` (the layers
    /// 1–3 result, e.g. the `topics.input.<port>` parameter) or the topic a
    /// Wiring announcement gives it, and resubscribes when an announcement
    /// moves it.
    pub fn input<T, F>(&self, port: &str, topic: &str, qos: QoSProfile, callback: F) -> Result<(), StepError>
    where
        T: Message,
        F: Fn(T) + Send + Sync + 'static,
    {
        self.subscribe(port, topic, qos, Arc::new(callback))
    }

    /// Input port `port` paired by request_id: `request_id` reads it from a
    /// message (the package does not know data types, D2). A ONCE runs only
    /// once this port has the input of its request; the handler gets it
    /// with [`StepRequest::input`]. The last `scheduler.input_buffer`
    /// request_ids are kept; a later input for the same request replaces
    /// the earlier one. `callback` still sees every message (e.g. for
    /// CONTINUOUS mode, which does not pair). Topic as for [`Self::input`].
    pub fn paired_input<T, R, F>(
        &self,
        port: &str,
        topic: &str,
        qos: QoSProfile,
        request_id: R,
        callback: F,
    ) -> Result<(), StepError>
    where
        T: Message,
        R: Fn(&T) -> String + Send + Sync + 'static,
        F: Fn(T) + Send + Sync + 'static,
    {
        self.kept_input(port, topic, qos, InputKind::Paired, request_id, callback)
    }

    /// External input port `port` (e.g. a prompt on a transient local
    /// topic; no request_id): a ONCE uses its newest message, which stays
    /// for the next ONCE. A ONCE waits for it only if it never had one.
    /// `callback` sees every message. Topic as for [`Self::input`].
    pub fn latest_input<T, F>(&self, port: &str, topic: &str, qos: QoSProfile, callback: F) -> Result<(), StepError>
    where
        T: Message,
        F: Fn(T) + Send + Sync + 'static,
    {
        self.kept_input(port, topic, qos, InputKind::Latest, |_: &T| String::new(), callback)
    }

    /// An input whose messages the package keeps for pairing.
    fn kept_input<T, R, F>(
        &self,
        port: &str,
        topic: &str,
        qos: QoSProfile,
        kind: InputKind,
        request_id: R,
        callback: F,
    ) -> Result<(), StepError>
    where
        T: Message,
        R: Fn(&T) -> String + Send + Sync + 'static,
        F: Fn(T) + Send + Sync + 'static,
    {
        let weak = Arc::downgrade(&self.shared);
        let name = port.to_string();
        let on_msg = Arc::new(move |m: T| {
            let rid = request_id(&m);
            let kept: AnyInput = Arc::new(m.clone());
            callback(m);
            if let Some(shared) = weak.upgrade() {
                shared.on_input(&name, &rid, kept);
            }
        });
        // Known to the buffer before any message can arrive on it.
        self.shared.ports.lock().unwrap().check_free(port)?;
        self.shared
            .kept
            .lock()
            .unwrap()
            .buffer
            .add_port(port, kind)
            .map_err(|e| StepError(e.to_string()))?;
        self.subscribe(port, topic, qos, on_msg)
    }

    fn subscribe<T: Message>(
        &self,
        port: &str,
        topic: &str,
        qos: QoSProfile,
        callback: Arc<dyn Fn(T) + Send + Sync>,
    ) -> Result<(), StepError> {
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

    /// Called for every ONCE command of this step once all its kept inputs
    /// (paired / latest ports) are there. STARTED is sent when the command
    /// arrives; if the inputs do not arrive within `StepCommand.timeout_ms`
    /// the package reports FAILED naming the missing ports and the handler
    /// is not called. The node ends the request with [`StepRequest::done`] /
    /// [`StepRequest::done_with`] /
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

/// One ONCE request for this step. End it with `done`, `done_with`, `failed` or
/// `timeout`; dropping it without one reports FAILED `dropped without result`.
pub struct StepRequest {
    shared: Weak<Shared>,
    request_id: String,
    params: Vec<(String, String)>,
    inputs: BTreeMap<String, AnyInput>,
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

    /// The input of port `port` for this request (paired port) or the
    /// newest one (latest port), shared rather than copied (inputs may be
    /// large, e.g. images); `None` for another port or another type.
    pub fn input<T: Message>(&self, port: &str) -> Option<Arc<T>> {
        Arc::clone(self.inputs.get(port)?).downcast::<T>().ok()
    }

    /// Report DONE.
    pub fn done(mut self) {
        self.finish(Outcome::Done);
    }

    /// Report DONE with `detail`, e.g. the items skipped when only some
    /// failed; an empty `detail` is the same as [`StepRequest::done`].
    pub fn done_with(mut self, detail: &str) {
        self.finish(Outcome::DoneWith(detail.to_string()));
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
        let timeout_ms = cmd.timeout_ms;
        let now = self.now();
        // The dispatcher lock is not held while node code runs: a handler
        // may finish its request at once.
        let switching = cmd.step == self.step && Mode::from_msg(cmd.mode) == Some(Mode::Continuous);
        let (previous, handled) = {
            let mut d = self.dispatcher.lock().unwrap();
            let previous = d.continuous_request().map(str::to_string);
            if switching {
                // ONCEs still waiting for inputs end before CONTINUOUS starts.
                let cancelled = self.kept.lock().unwrap().cancel_waiting();
                for id in cancelled {
                    let failed = Outcome::Failed(SWITCHED_TO_CONTINUOUS.to_string());
                    if let Some(status) = d.finish(&id, failed, now) {
                        self.publish(status);
                    }
                }
            }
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
                let pairing = self.kept.lock().unwrap().on_once(request_id, params, timeout_ms, now);
                match pairing {
                    OnceStart::Run(ready, params) => self.run_once(ready, params),
                    OnceStart::Fail(missing) => self.fail_missing(missing),
                    OnceStart::Wait => {}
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

    /// Call the ONCE handler with the request's inputs.
    fn run_once(self: &Arc<Self>, ready: Ready<AnyInput>, params: Vec<(String, String)>) {
        let request = StepRequest {
            shared: Arc::downgrade(self),
            request_id: ready.request_id,
            params,
            inputs: ready.inputs,
            finished: false,
        };
        let handler = self.handler.lock().unwrap().clone();
        match handler {
            Some(h) => h(request),
            None => drop(request),
        }
    }

    /// A kept input arrived: run the ONCE requests it completes.
    fn on_input(self: &Arc<Self>, port: &str, request_id: &str, msg: AnyInput) {
        let now = self.now();
        let ready = self.kept.lock().unwrap().on_data(port, request_id, msg, now);
        match ready {
            Ok(ready) => {
                for (r, params) in ready {
                    self.run_once(r, params);
                }
            }
            Err(e) => log_error!(self.node.logger(), "input: {e}"),
        }
    }

    /// FAILED for ONCE requests whose inputs did not arrive in time.
    fn expire_inputs(&self) {
        let now = self.now();
        let missing = self.kept.lock().unwrap().expire(now);
        for m in missing {
            self.fail_missing(m);
        }
    }

    fn fail_missing(&self, missing: Missing) {
        let now = self.now();
        let status = self.dispatcher.lock().unwrap().finish(
            &missing.request_id,
            Outcome::Failed(missing.detail()),
            now,
        );
        if let Some(status) = status {
            self.publish(status);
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
        ports.check_free(port)?;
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
    /// Port names are unique across both sides (G8).
    fn check_free(&self, port: &str) -> Result<(), StepError> {
        let taken = [(&self.base.inputs, "an input"), (&self.base.outputs, "an output")]
            .into_iter()
            .find(|(side, _)| side.contains_key(port));
        match taken {
            Some((_, what)) => Err(StepError(format!(
                "port '{port}' is already registered as {what}: port names must be unique across inputs and outputs (G8)"
            ))),
            None => Ok(()),
        }
    }

    fn rebuild_port(&mut self, node: &Node, dir: Direction, port: &str, topic: &str) -> Result<(), String> {
        let rebuild = self
            .rebuild
            .get_mut(&(dir, port.to_string()))
            .ok_or_else(|| format!("{dir:?} port '{port}' is not registered"))?;
        rebuild(node, topic).map_err(|e| format!("{dir:?} port '{port}' on '{topic}': {e}"))
    }
}

type Params = Vec<(String, String)>;

/// The input buffer and the `StepCommand.params` of the ONCE requests
/// waiting in it, kept under one lock so they never disagree.
struct Kept {
    buffer: InputBuffer<AnyInput>,
    /// Params of each waiting request, in arrival order.
    params: Vec<(String, Params)>,
}

/// What to do with a ONCE command once the buffer has seen it.
enum OnceStart {
    Run(Ready<AnyInput>, Params),
    Fail(Missing),
    Wait,
}

impl Kept {
    /// A ONCE command; when it waits, its params are kept until it runs,
    /// expires or is cancelled.
    fn on_once(&mut self, request_id: String, params: Params, timeout_ms: u32, now: Duration) -> OnceStart {
        match self.buffer.on_once(&request_id, timeout_ms, now) {
            Pairing::Ready(ready) => OnceStart::Run(ready, params),
            Pairing::Missing(m) => OnceStart::Fail(m),
            Pairing::Waiting => {
                self.params.push((request_id, params));
                OnceStart::Wait
            }
        }
    }

    fn on_data(
        &mut self,
        port: &str,
        request_id: &str,
        msg: AnyInput,
        now: Duration,
    ) -> Result<Vec<(Ready<AnyInput>, Params)>, crate::inputs::InputError> {
        let ready = self.buffer.on_data(port, request_id, msg, now)?;
        Ok(ready
            .into_iter()
            .map(|r| {
                let params = self.take_params(&r.request_id);
                (r, params)
            })
            .collect())
    }

    fn expire(&mut self, now: Duration) -> Vec<Missing> {
        if self.buffer.next_deadline().is_none_or(|d| d > now) {
            return Vec::new();
        }
        let missing = self.buffer.expire(now);
        for m in &missing {
            self.take_params(&m.request_id);
        }
        missing
    }

    fn cancel_waiting(&mut self) -> Vec<String> {
        let cancelled = self.buffer.cancel_waiting();
        for id in &cancelled {
            self.take_params(id);
        }
        cancelled
    }

    /// Params of waiting request `request_id` (the first one by that id).
    fn take_params(&mut self, request_id: &str) -> Params {
        match self.params.iter().position(|(r, _)| r == request_id) {
            Some(i) => self.params.remove(i).1,
            None => Vec::new(),
        }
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
            timeout_ms: msg.timeout_ms,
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
