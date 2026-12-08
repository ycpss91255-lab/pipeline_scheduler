#!/usr/bin/env python3
"""Test helper for the scheduler node integration test (test/scheduler_node.sh).

Talks to the scheduler node `<sched>` (its full name, e.g. /vision/pipeline_scheduler)
through rclpy and the generated pipeline_scheduler_msgs Python bindings.

  probe.py fake <sched> <steps,comma,separated> <commands_file> <ready_file>
      Fake module: for every StepCommand whose step is listed, appends one
      line `<request_id> <step> <mode> <k=v,...>` to <commands_file>, then
      publishes StepStatus STARTED and DONE for it. Other steps get no answer.
      Touches <ready_file> once connected to <sched> (see wait_connected);
      exits 1 without it if that takes over 15 s. Runs until killed.
  probe.py record <sched> <out_file> <ready_file>
      Appends one line `<request_id> <step> <state> <duration_ms> <detail>` to
      <out_file> per message on <sched>/action_log. Touches <ready_file> once
      connected to <sched>; exits 1 without it after 15 s. Runs until killed.
  probe.py wiring <sched>
      Prints one line `<step> <port> <topic>` per entry of the first Wiring
      message (transient local) and exits; exit 1 if none within 10 s.
  probe.py run <sched> <pipeline> [key=value ...]
      Calls <sched>/run; prints `accepted=<True|False> request_id=<id> reason=<reason>`.
"""

import sys
import time
from pathlib import Path

import rclpy
from rclpy.qos import DurabilityPolicy, HistoryPolicy, QoSProfile, ReliabilityPolicy

from diagnostic_msgs.msg import KeyValue
from pipeline_scheduler_msgs.msg import StepCommand, StepStatus, Wiring
from pipeline_scheduler_msgs.srv import Run


def qos(depth, durability=DurabilityPolicy.VOLATILE):
    return QoSProfile(
        reliability=ReliabilityPolicy.RELIABLE,
        durability=durability,
        history=HistoryPolicy.KEEP_LAST,
        depth=depth,
    )


CONNECT_S = 15


def wait_connected(node, ready_file, connected):
    """Spin until connected() holds, then touch ready_file; False after CONNECT_S."""
    end = time.monotonic() + CONNECT_S
    while not connected():
        if time.monotonic() >= end:
            print("not connected to the scheduler", file=sys.stderr)
            return False
        rclpy.spin_once(node, timeout_sec=0.1)
    # The graph shows the peer slightly before its endpoint matches ours.
    end = time.monotonic() + 0.3
    while time.monotonic() < end:
        rclpy.spin_once(node, timeout_sec=0.1)
    Path(ready_file).touch()
    return True


def append(path, line):
    with open(path, "a", encoding="utf-8") as f:
        f.write(line + "\n")


def fake(node, sched, steps, commands_file, ready_file):
    steps = set(steps.split(","))
    pub = node.create_publisher(StepStatus, f"{sched}/step_status", qos(100))

    def on_command(cmd):
        if cmd.step not in steps:
            return
        params = ",".join(f"{p.key}={p.value}" for p in cmd.params)
        append(commands_file, f"{cmd.request_id} {cmd.step} {cmd.mode} {params}")
        for state in (StepStatus.STARTED, StepStatus.DONE):
            msg = StepStatus(request_id=cmd.request_id, step=cmd.step, state=state)
            msg.stamp = node.get_clock().now().to_msg()
            pub.publish(msg)

    command_topic = f"{sched}/step_command"
    node.create_subscription(StepCommand, command_topic, on_command, qos(10))
    # the scheduler publishes the commands and has matched our status publisher
    if not wait_connected(
        node, ready_file,
        lambda: node.count_publishers(command_topic) > 0 and pub.get_subscription_count() > 0,
    ):
        return 1
    rclpy.spin(node)
    return 0


def record(node, sched, out_file, ready_file):
    def on_log(msg):
        append(out_file, f"{msg.request_id} {msg.step} {msg.state} {msg.duration_ms} {msg.detail}")

    log_topic = f"{sched}/action_log"
    node.create_subscription(StepStatus, log_topic, on_log, qos(100))
    if not wait_connected(node, ready_file, lambda: node.count_publishers(log_topic) > 0):
        return 1
    rclpy.spin(node)
    return 0


def wiring(node, sched):
    got = []
    node.create_subscription(
        Wiring, f"{sched}/wiring", got.append, qos(1, DurabilityPolicy.TRANSIENT_LOCAL)
    )
    end = time.monotonic() + 10
    while not got and time.monotonic() < end:
        rclpy.spin_once(node, timeout_sec=0.2)
    if not got:
        print("no Wiring message", file=sys.stderr)
        return 1
    for e in got[0].entries:
        print(f"{e.step} {e.port} {e.topic}")
    return 0


def run(node, sched, pipeline, pairs):
    client = node.create_client(Run, f"{sched}/run")
    if not client.wait_for_service(timeout_sec=10):
        print("service not available", file=sys.stderr)
        return 1
    # wait_for_service only sees the request side; give the response side a
    # moment to match too, or the reply can be lost (ROS 2 Humble).
    end = time.monotonic() + 0.5
    while time.monotonic() < end:
        rclpy.spin_once(node, timeout_sec=0.1)
    req = Run.Request(pipeline=pipeline, deadline_ms=0)
    req.params = [KeyValue(key=k, value=v) for k, v in (p.split("=", 1) for p in pairs)]
    future = client.call_async(req)
    rclpy.spin_until_future_complete(node, future, timeout_sec=10)
    if not future.done():
        print("no response", file=sys.stderr)
        return 1
    res = future.result()
    print(f"accepted={res.accepted} request_id={res.request_id} reason={res.reason}")
    return 0


def main(argv):
    rclpy.init()
    node = rclpy.create_node(f"probe_{argv[0]}")
    try:
        if argv[0] == "fake":
            return fake(node, *argv[1:5])
        elif argv[0] == "record":
            return record(node, *argv[1:4])
        elif argv[0] == "wiring":
            return wiring(node, argv[1])
        elif argv[0] == "run":
            return run(node, argv[1], argv[2], argv[3:])
        else:
            print(__doc__, file=sys.stderr)
            return 2
    finally:
        node.destroy_node()
        rclpy.try_shutdown()


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
