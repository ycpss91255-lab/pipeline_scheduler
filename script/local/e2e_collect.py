import json
import os
import re
import subprocess
import sys
import time
from pathlib import Path

import rclpy
from diagnostic_msgs.msg import KeyValue
from pipeline_scheduler_msgs.msg import StepStatus
from pipeline_scheduler_msgs.srv import Run
from std_msgs.msg import String

ROS_ARGS = ["--ros-args", "-r", "__ns:=/e2e"]
SCHED = "/e2e/pipeline_scheduler"


def scheduler(config):
    return ["pipeline_scheduler", *ROS_ARGS,
            "-p", f"pipelines.configs:=[/work/example/{config}]",
            "-p", "action_log.path:=/tmp/action_log.jsonl",
            "-p", "scheduler.tick_ms:=50"]


def collect(node):
    output = {}
    events = []
    publisher = node.create_publisher(String, "/e2e_ext/prompt", 10)
    node.create_timer(0.2, lambda: publisher.publish(String(data="hello")))

    def receive(msg):
        rid, sep, payload = msg.data.partition("|")
        if sep:
            output[rid] = payload

    node.create_subscription(String, "/e2e/chain/b/out", receive, 10)
    node.create_subscription(StepStatus, f"{SCHED}/action_log", events.append, 100)
    client = node.create_client(Run, f"{SCHED}/run")

    def wait_for(condition, seconds):
        end = time.monotonic() + seconds
        while not condition() and time.monotonic() < end:
            rclpy.spin_once(node, timeout_sec=0.1)
        return condition()

    def run(pipeline, params):
        future = client.call_async(Run.Request(pipeline=pipeline, params=params))
        if not wait_for(future.done, 10):
            raise TimeoutError(f"Run {pipeline}")
        return future.result()

    if not wait_for(lambda: publisher.get_subscription_count() and node.count_publishers("/e2e/chain/b/out")
                    and node.count_subscribers("/e2e/chain/a/out") and client.service_is_ready(), 30):
        raise TimeoutError("waiting for pipeline wiring")
    wait_for(lambda: False, 2)
    response = run("chain", [KeyValue(key="level", value="3")])
    rid = response.request_id
    if response.accepted:
        wait_for(lambda: rid in output and any(e.request_id == rid and e.step == "b"
                 and e.state == StepStatus.DONE for e in events), 15)
    unknown = run("unknown", [])
    log = [e for e in events if e.request_id == rid]
    states = {StepStatus.STARTED: "STARTED", StepStatus.DONE: "DONE"}
    return dict(accepted=response.accepted, request_id=rid, output=output.get(rid),
                action_log=[f"{e.step} {states.get(e.state, e.state)}" for e in log],
                duration_ms={e.step: e.duration_ms for e in log if e.state == StepStatus.DONE},
                unknown_accepted=unknown.accepted)


def check_invalid_config():
    try:
        invalid = subprocess.run(scheduler("invalid.toml"), capture_output=True, text=True, timeout=20,
                                 env={**os.environ, "ROS_NODE_READY_DIR": "/tmp/invalid-ready"})
    except subprocess.TimeoutExpired:
        return None, None
    match = re.search(r"refusing to start: (\d+) error", invalid.stderr + invalid.stdout)
    if not match:
        print(invalid.stderr, invalid.stdout, file=sys.stderr)
    return invalid.returncode, int(match[1]) if match else None


def main(path):
    config_exit, config_errors = check_invalid_config()
    processes = [subprocess.Popen(scheduler("config.toml"))]
    try:
        end = time.monotonic() + 30
        while not Path("/tmp/ready/e2e.pipeline_scheduler").exists():
            if processes[0].poll() is not None or time.monotonic() >= end:
                raise RuntimeError("scheduler not ready")
            time.sleep(0.1)
        for name in ("fake_a", "fake_b"):
            processes.append(subprocess.Popen([f".ros_ws/target/debug/{name}", *ROS_ARGS,
                              "--params-file", "test/fixtures/sched_e2e/config/fakes.param.yaml"]))
        rclpy.init()
        node = rclpy.create_node("example_driver")
        actual = collect(node)
        node.destroy_node()
        rclpy.shutdown()
        actual.update(config_exit=config_exit, config_errors=config_errors)
        path.write_text(json.dumps(actual))
    finally:
        for process in processes:
            process.terminate()
        for process in processes:
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()


if __name__ == "__main__":
    main(Path(sys.argv[1]))
