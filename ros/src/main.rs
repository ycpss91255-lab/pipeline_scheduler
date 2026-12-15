use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use pipeline_scheduler::rclrs::*;
use pipeline_scheduler_app::{
    run_response, state_from_code, step_command, step_status, LogLine, RequestPipelines, Stamp,
};
use pipeline_scheduler_contract::{wiring_table, Mode};
use pipeline_scheduler_core::{Action, Event, LogRecord, RunRequest, Scheduler, StepStatus};
use ros_env::builtin_interfaces::msg::Time;
use ros_env::diagnostic_msgs::msg::KeyValue;
use ros_env::pipeline_scheduler_msgs::msg::{
    StepCommand as StepCommandMsg, StepStatus as StepStatusMsg, Wiring, WiringEntry,
};
use ros_env::pipeline_scheduler_msgs::srv::{Run, Run_Request, Run_Response};

const NODE_NAME: &str = "pipeline_scheduler";
const CONFIGS_PARAM: &str = "pipelines.configs";
const LOG_PATH_PARAM: &str = "action_log.path";
const TICK_PARAM: &str = "scheduler.tick_ms";
const ERROR_THROTTLE: Duration = Duration::from_secs(1);
const STARTUP_MATCH_WAIT_MS: u64 = 5000;
const STOP_FLUSH: Duration = Duration::from_millis(500);

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{NODE_NAME}: {e}");
            ExitCode::FAILURE
        }
    }
}

struct State {
    scheduler: Scheduler,
    requests: RequestPipelines,
    step_pipelines: HashMap<String, String>,
    node: Node,
    status_topic: String,
    steps: usize,
    started: bool,
    log_file: File,
    command_pub: Publisher<StepCommandMsg>,
    action_log_pub: Publisher<StepStatusMsg>,
    logger: Logger,
    start: Instant,
}

impl State {
    fn now_ms(&self) -> u64 {
        u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn apply(&mut self, actions: &[Action]) {
        for action in actions {
            match action {
                Action::Command { .. } => self.publish_command(action),
                Action::WarnContinuousRetry { step, resends } => {
                    log_warn!(
                        &self.logger,
                        "step '{step}' has not reported status after {resends} CONTINUOUS retries"
                    );
                }
                Action::Log(record) => self.record(record),
                Action::Finished {
                    request_id,
                    outcome,
                } => {
                    log_info!(&self.logger, "request {request_id} finished: {outcome:?}");
                }
                Action::Accepted { .. } | Action::Rejected { .. } => {}
            }
        }
        self.requests.forget_finished(actions);
    }

    fn publish_command(&self, action: &Action) {
        let Some(cmd) = step_command(action) else {
            return;
        };
        let msg = StepCommandMsg {
            request_id: cmd.request_id,
            step: cmd.step,
            mode: cmd.mode,
            params: cmd
                .params
                .into_iter()
                .map(|(key, value)| KeyValue { key, value })
                .collect(),
            timeout_ms: cmd.timeout_ms,
            skipped_inputs: cmd.skipped_inputs,
        };
        if let Err(e) = self.command_pub.publish(msg) {
            log_error!(
                self.logger.throttle(ERROR_THROTTLE),
                "step_command: publish failed: {e}"
            );
        }
    }

    fn record(&mut self, record: &LogRecord) {
        let stamp = wall_stamp();
        let pipeline = self
            .requests
            .pipeline_of(&record.request_id)
            .or_else(|| self.step_pipelines.get(&record.step).map(String::as_str))
            .unwrap_or_default();
        let line = LogLine::new(record, pipeline, stamp);
        if let Err(e) = line
            .write_to(&mut self.log_file)
            .and_then(|()| self.log_file.flush())
        {
            log_error!(
                self.logger.throttle(ERROR_THROTTLE),
                "action log file: write failed: {e}"
            );
        }
        let s = step_status(record, stamp);
        let msg = StepStatusMsg {
            request_id: s.request_id,
            step: s.step,
            state: s.state,
            detail: s.detail,
            duration_ms: s.duration_ms,
            stamp: Time {
                sec: s.stamp.sec,
                nanosec: s.stamp.nanosec,
            },
        };
        if let Err(e) = self.action_log_pub.publish(msg) {
            log_error!(
                self.logger.throttle(ERROR_THROTTLE),
                "action_log: publish failed: {e}"
            );
        }
    }

    fn on_run(&mut self, req: Run_Request, info: ServiceInfo) -> Run_Response {
        let pipeline = req.pipeline.clone();
        let guid: Vec<String> = info
            .request_id
            .writer_guid
            .iter()
            .map(|b| format!("{:02x}", *b as u8))
            .collect();
        let guid = guid.concat();
        log_debug!(
            &self.logger,
            "run request: writer_guid={guid} sequence_number={}",
            info.request_id.sequence_number
        );
        let run = RunRequest {
            pipeline: req.pipeline,
            outputs: req.outputs,
            deadline_ms: u64::from(req.deadline_ms),
            params: req
                .params
                .into_iter()
                .map(|kv| (kv.key, kv.value))
                .collect(),
        };
        let now = self.now_ms();
        let actions = self.scheduler.handle(Event::Run(run), now);
        self.requests.on_run(&pipeline, &actions);
        self.apply(&actions);
        let mut res = Run_Response::default();
        if let Some(r) = actions.iter().find_map(run_response) {
            res.request_id = r.request_id;
            res.accepted = r.accepted;
            res.reason = r.reason;
        }
        log_debug!(
            &self.logger,
            "run response: writer_guid={guid} sequence_number={} accepted={} request_id={}",
            info.request_id.sequence_number,
            res.accepted,
            res.request_id
        );
        res
    }

    fn on_status(&mut self, msg: StepStatusMsg) {
        let state = match state_from_code(msg.state) {
            Ok(s) => s,
            Err(e) => {
                log_warn!(
                    &self.logger,
                    "step_status from step '{}': {e}; ignored",
                    msg.step
                );
                return;
            }
        };
        let status = StepStatus {
            request_id: msg.request_id,
            step: msg.step,
            state,
            detail: msg.detail,
        };
        let now = self.now_ms();
        let actions = self.scheduler.handle(Event::Status(status), now);
        self.apply(&actions);
    }

    fn on_tick(&mut self) {
        let now = self.now_ms();
        if !self.started {
            self.try_startup(now);
        }
        let actions = self.scheduler.handle(Event::Tick, now);
        self.apply(&actions);
    }

    fn try_startup(&mut self, now: u64) {
        let matched = self.command_pub.get_subscription_count().unwrap_or(0);
        if matched < self.steps {
            if now < STARTUP_MATCH_WAIT_MS {
                return;
            }
            log_warn!(
                &self.logger,
                "{}: {matched} of {} subscription(s) matched after {STARTUP_MATCH_WAIT_MS} ms; sending CONTINUOUS anyway",
                self.command_pub.topic_name(),
                self.steps
            );
        }
        self.started = true;
        if self.steps > 0 {
            let command_topic = self.command_pub.topic_name();
            log_info!(
                &self.logger,
                "startup at {now} ms: {} publisher(s) {}/{}; {command_topic} subscription(s) in graph {}, matched {matched}; sending CONTINUOUS",
                self.status_topic,
                self.node.count_publishers(&self.status_topic).unwrap_or(0),
                self.steps,
                self.node.count_subscriptions(&command_topic).unwrap_or(0)
            );
        }
        let actions = self.scheduler.handle(Event::Startup, now);
        self.apply(&actions);
    }
}

fn wall_stamp() -> Stamp {
    let d = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    Stamp {
        sec: i32::try_from(d.as_secs()).unwrap_or(i32::MAX),
        nanosec: d.subsec_nanos(),
    }
}

fn profile(depth: u32) -> QoSProfile {
    QoSProfile::topics_default()
        .reliable()
        .volatile()
        .keep_last(depth)
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let context = Context::default_from_env()?;
    let mut executor = context.create_basic_executor();
    let node = executor.create_node(
        NODE_NAME.arguments(pipeline_scheduler::params::cli_param_args(std::env::args())),
    )?;
    let mut readiness = pipeline_scheduler::ready::Readiness::begin(&node)?;

    let configs = node
        .declare_parameter::<Arc<[Arc<str>]>>(CONFIGS_PARAM)
        .mandatory()
        .map_err(|e| format!("parameter '{CONFIGS_PARAM}': {e}"))?;
    let log_path = node
        .declare_parameter::<Arc<str>>(LOG_PATH_PARAM)
        .mandatory()
        .map_err(|e| format!("parameter '{LOG_PATH_PARAM}': {e}"))?;
    let tick = node
        .declare_parameter::<i64>(TICK_PARAM)
        .mandatory()
        .map_err(|e| format!("parameter '{TICK_PARAM}': {e}"))?;
    let tick_ms = u64::try_from(tick.get())
        .ok()
        .filter(|t| *t >= 1)
        .ok_or_else(|| {
            format!(
                "parameter '{TICK_PARAM}': invalid value {} (expected an integer >= 1)",
                tick.get()
            )
        })?;

    let config_files: Vec<PathBuf> = configs.get().iter().map(|p| PathBuf::from(&**p)).collect();
    let ns = node.namespace();
    let loaded = pipeline_scheduler::load::load(&config_files, &ns).map_err(|errors| {
        let mut text = format!("refusing to start: {} error(s)", errors.len());
        for e in errors {
            text.push_str("\n  error: ");
            text.push_str(&e);
        }
        text
    })?;
    let logger = node.logger().clone();
    for w in &loaded.warnings {
        log_warn!(&logger, "{w}");
    }

    let log_path = PathBuf::from(&*log_path.get());
    if let Some(dir) = log_path.parent().filter(|d| !d.as_os_str().is_empty()) {
        fs::create_dir_all(dir)
            .map_err(|e| format!("parameter '{LOG_PATH_PARAM}': {}: {e}", dir.display()))?;
    }
    let log_file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .map_err(|e| format!("parameter '{LOG_PATH_PARAM}': {}: {e}", log_path.display()))?;

    let command_pub = node.create_publisher::<StepCommandMsg>("~/step_command".qos(profile(10)))?;
    let action_log_pub =
        node.create_publisher::<StepStatusMsg>("~/action_log".qos(profile(100)))?;
    let wiring_qos = QoSProfile::topics_default()
        .reliable()
        .transient_local()
        .keep_last(1);
    let wiring_pub = node.create_publisher::<Wiring>("~/wiring".qos(wiring_qos))?;

    let entries = loaded
        .configs
        .iter()
        .flat_map(|c| wiring_table(c, &ns))
        .map(|e| WiringEntry {
            step: e.step,
            port: e.port,
            topic: e.topic,
        })
        .collect();
    wiring_pub.publish(Wiring { entries })?;

    let step_pipelines: HashMap<String, String> = loaded
        .configs
        .iter()
        .flat_map(|c| c.steps.iter().map(|s| (s.name.clone(), c.name.clone())))
        .collect();
    let realtime = loaded
        .configs
        .iter()
        .flat_map(|c| &c.steps)
        .any(|s| s.mode == Mode::Realtime);
    let steps = if realtime { step_pipelines.len() } else { 0 };

    let state = Arc::new(Mutex::new(State {
        scheduler: loaded.scheduler,
        requests: RequestPipelines::default(),
        step_pipelines,
        node: Arc::clone(&node),
        status_topic: String::new(),
        steps,
        started: false,
        log_file,
        command_pub,
        action_log_pub,
        logger,
        start: Instant::now(),
    }));

    let s = Arc::clone(&state);
    let status_sub = node.create_subscription(
        "~/step_status".qos(profile(100)),
        move |msg: StepStatusMsg| s.lock().unwrap().on_status(msg),
    )?;
    state.lock().unwrap().status_topic = status_sub.topic_name();
    let s = Arc::clone(&state);
    let _run_srv = node
        .create_service::<Run, _>("~/run", move |req: Run_Request, info: ServiceInfo| {
            s.lock().unwrap().on_run(req, info)
        })?;
    let s = Arc::clone(&state);
    let _timer = node.create_timer_repeating(Duration::from_millis(tick_ms), move || {
        s.lock().unwrap().on_tick()
    })?;

    pipeline_scheduler::shutdown::halt_on_signals(executor.commands().clone())?;
    readiness.ready()?;

    executor.spin(SpinOptions::default()).first_error()?;
    let stopped = {
        let mut s = state.lock().unwrap();
        let now = s.now_ms();
        let actions = s.scheduler.handle(Event::Shutdown, now);
        s.apply(&actions);
        actions.iter().any(|a| matches!(a, Action::Command { .. }))
    };
    if stopped {
        std::thread::sleep(STOP_FLUSH);
    }
    readiness.finish()?;
    Ok(())
}
