use std::any::Any;
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use rclrs::rosidl_runtime_rs::Message;
use rclrs::{
    log_error, IntoPrimitiveOptions, MandatoryParameter, Node, Publisher, QoSProfile, RclrsError,
    Subscription, Timer, QOS_PROFILE_DEFAULT,
};
use ros_env::diagnostic_msgs::msg::KeyValue;
use ros_env::pipeline_scheduler_msgs::msg::{StepCommand, StepStatus, Wiring, WiringEntry};

use crate::command::{Action, Command, Dispatcher, Mode, Outcome, SWITCHED_TO_CONTINUOUS};
use crate::inputs::{InputBuffer, InputKind, Missing, Pairing, Ready};
use crate::params::{
    scheduler_topics, PARAM_INPUT_BUFFER, PARAM_SCHEDULER_NODE, PARAM_STEP, PARAM_WIRING_ENABLED,
};
use crate::status::Status;
use crate::wiring::{Direction, Entry, PortTopics, WiringState};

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
type Rebuild = Box<dyn FnMut(&Node, &str) -> Result<(), RclrsError> + Send>;
type AnyInput = Arc<dyn Any + Send + Sync>;

const EXPIRE_PERIOD: Duration = Duration::from_millis(10);

fn command_qos() -> QoSProfile {
    QOS_PROFILE_DEFAULT.reliable().volatile().keep_last(10)
}

fn status_qos() -> QoSProfile {
    QOS_PROFILE_DEFAULT.reliable().volatile().keep_last(100)
}

fn wiring_qos() -> QoSProfile {
    QOS_PROFILE_DEFAULT
        .reliable()
        .transient_local()
        .keep_last(1)
}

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
    kept: Mutex<Kept>,
    _params: (
        MandatoryParameter<Arc<str>>,
        MandatoryParameter<Arc<str>>,
        MandatoryParameter<bool>,
        MandatoryParameter<i64>,
    ),
}

struct Ports {
    step: String,
    enabled: bool,
    base: PortTopics,
    table: Vec<Entry>,
    state: WiringState,
    rebuild: HashMap<(Direction, String), Rebuild>,
}

impl StepNode {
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

        let status_pub =
            node.create_publisher::<StepStatus>(topics.step_status.as_str().qos(status_qos()))?;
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
            kept: Mutex::new(Kept {
                buffer: inputs,
                params: Vec::new(),
            }),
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

    pub fn input<T, F>(
        &self,
        port: &str,
        topic: &str,
        qos: QoSProfile,
        callback: F,
    ) -> Result<(), StepError>
    where
        T: Message,
        F: Fn(T) + Send + Sync + 'static,
    {
        self.subscribe(port, topic, qos, Arc::new(callback))
    }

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

    pub fn latest_input<T, F>(
        &self,
        port: &str,
        topic: &str,
        qos: QoSProfile,
        callback: F,
    ) -> Result<(), StepError>
    where
        T: Message,
        F: Fn(T) + Send + Sync + 'static,
    {
        self.kept_input(
            port,
            topic,
            qos,
            InputKind::Latest,
            |_: &T| String::new(),
            callback,
        )
    }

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
            drop(sub.take());
            let cb = Arc::clone(&callback);
            sub = Some(node.create_subscription(topic.qos(qos), move |m: T| cb(m))?);
            Ok(())
        });
        self.shared.add_port(Direction::Input, port, topic, rebuild)
    }

    pub fn output<T: Message>(
        &self,
        port: &str,
        topic: &str,
        qos: QoSProfile,
    ) -> Result<OutputPort<T>, StepError> {
        let slot: Arc<Mutex<Option<Publisher<T>>>> = Arc::new(Mutex::new(None));
        let target = Arc::clone(&slot);
        let rebuild: Rebuild = Box::new(move |node: &Node, topic: &str| {
            let publisher = node.create_publisher::<T>(topic.qos(qos))?;
            *target.lock().unwrap() = Some(publisher);
            Ok(())
        });
        self.shared
            .add_port(Direction::Output, port, topic, rebuild)?;
        Ok(OutputPort { slot })
    }

    pub fn on_command<F>(&self, handler: F)
    where
        F: Fn(StepRequest) + Send + Sync + 'static,
    {
        *self.shared.handler.lock().unwrap() = Some(Arc::new(handler));
    }

    pub fn on_continuous<S, P>(&self, start: S, stop: P)
    where
        S: Fn(ContinuousStart) + Send + Sync + 'static,
        P: Fn(&str) + Send + Sync + 'static,
    {
        *self.shared.continuous.lock().unwrap() = Some((Arc::new(start), Arc::new(stop)));
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContinuousStart {
    pub request_id: String,
    pub params: Vec<(String, String)>,
}

pub struct OutputPort<T: Message> {
    slot: Arc<Mutex<Option<Publisher<T>>>>,
}

impl<T: Message> OutputPort<T> {
    pub fn publish(&self, msg: T) -> Result<(), RclrsError> {
        let publisher = self.slot.lock().unwrap().clone();
        match publisher {
            Some(p) => p.publish(msg),
            None => unreachable!("output port without publisher"),
        }
    }
}

pub struct StepRequest {
    shared: Weak<Shared>,
    request_id: String,
    params: Vec<(String, String)>,
    inputs: BTreeMap<String, AnyInput>,
    finished: bool,
}

impl StepRequest {
    pub fn request_id(&self) -> &str {
        &self.request_id
    }

    pub fn params(&self) -> &[(String, String)] {
        &self.params
    }

    pub fn input<T: Message>(&self, port: &str) -> Option<Arc<T>> {
        Arc::clone(self.inputs.get(port)?).downcast::<T>().ok()
    }

    pub fn done(mut self) {
        self.finish(Outcome::Done);
    }

    pub fn done_with(mut self, detail: &str) {
        self.finish(Outcome::DoneWith(detail.to_string()));
    }

    pub fn failed(mut self, reason: &str) {
        self.finish(Outcome::Failed(reason.to_string()));
    }

    pub fn timeout(mut self, reason: &str) {
        self.finish(Outcome::Timeout(reason.to_string()));
    }

    fn finish(&mut self, outcome: Outcome) {
        self.finished = true;
        if let Some(shared) = self.shared.upgrade() {
            let now = shared.now();
            let status = shared
                .dispatcher
                .lock()
                .unwrap()
                .finish(&self.request_id, outcome, now);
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
        let skipped = cmd.skipped_inputs.clone();
        let now = self.now();
        let switching = cmd.step == self.step && Mode::from_msg(cmd.mode) == Some(Mode::Continuous);
        let (previous, handled) = {
            let mut d = self.dispatcher.lock().unwrap();
            let previous = d.continuous_request().map(str::to_string);
            if switching {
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
        if let (Action::StartContinuous { .. } | Action::Stop, Some(old)) =
            (&handled.action, &previous)
        {
            if let Some((_, stop)) = &hooks {
                stop(old);
            }
        }
        for status in handled.statuses {
            self.publish(status);
        }
        match handled.action {
            Action::RunOnce { request_id, params } => {
                let pairing = self
                    .kept
                    .lock()
                    .unwrap()
                    .on_once(request_id, params, &skipped, timeout_ms, now);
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

    fn on_input(self: &Arc<Self>, port: &str, request_id: &str, msg: AnyInput) {
        let now = self.now();
        let ready = self
            .kept
            .lock()
            .unwrap()
            .on_data(port, request_id, msg, now);
        match ready {
            Ok(ready) => {
                for (r, params) in ready {
                    self.run_once(r, params);
                }
            }
            Err(e) => log_error!(self.node.logger(), "input: {e}"),
        }
    }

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

    fn add_port(
        &self,
        dir: Direction,
        port: &str,
        topic: &str,
        rebuild: Rebuild,
    ) -> Result<(), StepError> {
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
    fn check_free(&self, port: &str) -> Result<(), StepError> {
        let taken = [
            (&self.base.inputs, "an input"),
            (&self.base.outputs, "an output"),
        ]
        .into_iter()
        .find(|(side, _)| side.contains_key(port));
        match taken {
            Some((_, what)) => Err(StepError(format!(
                "port '{port}' is already registered as {what}: port names must be unique across inputs and outputs (G8)"
            ))),
            None => Ok(()),
        }
    }

    fn rebuild_port(
        &mut self,
        node: &Node,
        dir: Direction,
        port: &str,
        topic: &str,
    ) -> Result<(), String> {
        let rebuild = self
            .rebuild
            .get_mut(&(dir, port.to_string()))
            .ok_or_else(|| format!("{dir:?} port '{port}' is not registered"))?;
        rebuild(node, topic).map_err(|e| format!("{dir:?} port '{port}' on '{topic}': {e}"))
    }
}

type Params = Vec<(String, String)>;

struct Kept {
    buffer: InputBuffer<AnyInput>,
    params: Vec<(String, Params)>,
}

enum OnceStart {
    Run(Ready<AnyInput>, Params),
    Fail(Missing),
    Wait,
}

impl Kept {
    fn on_once(
        &mut self,
        request_id: String,
        params: Params,
        skipped: &[String],
        timeout_ms: u32,
        now: Duration,
    ) -> OnceStart {
        match self
            .buffer
            .on_once_skipping(&request_id, skipped, timeout_ms, now)
        {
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

    fn take_params(&mut self, request_id: &str) -> Params {
        match self.params.iter().position(|(r, _)| r == request_id) {
            Some(i) => self.params.remove(i).1,
            None => Vec::new(),
        }
    }
}

impl From<StepCommand> for Command {
    fn from(msg: StepCommand) -> Self {
        Command {
            request_id: msg.request_id,
            step: msg.step,
            mode: msg.mode,
            params: msg
                .params
                .into_iter()
                .map(|KeyValue { key, value }| (key, value))
                .collect(),
            timeout_ms: msg.timeout_ms,
            skipped_inputs: msg.skipped_inputs,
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
        Entry {
            step: e.step,
            port: e.port,
            topic: e.topic,
        }
    }
}

fn mandatory<T: rclrs::ParameterVariant + 'static>(
    node: &Node,
    name: &str,
) -> Result<MandatoryParameter<T>, StepError> {
    node.declare_parameter::<T>(name)
        .mandatory()
        .map_err(|e| StepError(format!("parameter '{name}': {e}")))
}
