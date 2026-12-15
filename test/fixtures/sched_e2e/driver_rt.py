#!/usr/bin/env python3
import os
import re
import sys
import time

import rclpy
from rclpy.qos import DurabilityPolicy, HistoryPolicy, QoSProfile, ReliabilityPolicy

from pipeline_scheduler_msgs.msg import StepCommand, StepStatus
from pipeline_scheduler_msgs.srv import Run
from std_msgs.msg import String

SCHED = "/rte/pipeline_scheduler"
RT_OUT = "/rte/live/rt/out"
A_OUT = "/rte/live/a/out"
CONT = "continuous-rt"
STARTED, DONE = StepStatus.STARTED, StepStatus.DONE

fails = 0


def ok(msg):
    print(f"ok:   {msg}", flush=True)


def fail(msg):
    global fails
    fails += 1
    print(f"FAIL: {msg}", flush=True)


def qos(depth):
    return QoSProfile(
        reliability=ReliabilityPolicy.RELIABLE,
        durability=DurabilityPolicy.VOLATILE,
        history=HistoryPolicy.KEEP_LAST,
        depth=depth,
    )


def spin_until(node, cond, seconds):
    end = time.monotonic() + seconds
    while not cond() and time.monotonic() < end:
        rclpy.spin_once(node, timeout_sec=0.1)
    return cond()


def seq(data):
    m = re.fullmatch(r"rt-(\d+)", data)
    return int(m.group(1)) if m else None


def main(out_dir):
    rclpy.init()
    node = rclpy.create_node("rt_driver")

    rt_seen = []
    node.create_subscription(String, RT_OUT, lambda m: rt_seen.append(m.data), qos(10))
    a_seen = []
    node.create_subscription(String, A_OUT, lambda m: a_seen.append(m.data), qos(10))
    log = []
    node.create_subscription(StepStatus, f"{SCHED}/action_log", log.append, qos(100))
    commands = []
    node.create_subscription(StepCommand, f"{SCHED}/step_command", commands.append, qos(10))

    late_rt = os.getenv("LATE_RT") == "1"

    def fakes_up():
        names = [n for n, _ in node.get_node_names_and_namespaces()]
        return "fake_a" in names and (late_rt or "fake_rt" in names)

    if not spin_until(node, fakes_up, 30):
        fail("expected fake nodes not up within 30 s")
        return 1
    spin_until(node, lambda: False, 1)
    with open(os.path.join(out_dir, "driver_ready"), "w", encoding="utf-8") as f:
        f.write("1\n")

    if late_rt:
        def continuous_count():
            return sum(c.step == "rt" and c.mode == StepCommand.CONTINUOUS and c.request_id == CONT for c in commands)

        if not spin_until(node, continuous_count, 15):
            fail("no initial CONTINUOUS for rt")
            return 1
        with open(os.path.join(out_dir, "first_continuous"), "w", encoding="utf-8") as f:
            f.write(CONT)

        if not spin_until(node, lambda: any(m.request_id == CONT and m.state == STARTED for m in log), 10):
            fail(f"no STARTED for {CONT} within 10 s (CONTINUOUS seen: {continuous_count()})")
            return 1
        spin_until(node, lambda: False, 0.5)
        count = continuous_count()
        if count < 2:
            fail(f"expected a resend for {CONT}, saw {count} command(s)")
        if spin_until(node, lambda: continuous_count() > count, 3):
            fail(f"CONTINUOUS for {CONT} repeated after STARTED")

    if spin_until(node, lambda: len(rt_seen) >= 3, 15):
        ok(f"realtime step publishes on its announced topic {RT_OUT} without any Run ({rt_seen[:3]} ...)")
    else:
        fail(f"no realtime data on {RT_OUT} within 15 s (got {rt_seen})")
        print(f"driver: StepCommand seen on {SCHED}/step_command: {[(c.request_id, c.step, c.mode) for c in commands]}", flush=True)
        return 1

    client = node.create_client(Run, f"{SCHED}/run")
    if not client.wait_for_service(timeout_sec=10):
        fail(f"{SCHED}/run not available")
        return 1

    newest = max(s for s in map(seq, rt_seen) if s is not None)
    sent = time.monotonic()
    future = client.call_async(Run.Request(pipeline="live", deadline_ms=0, params=[]))
    rclpy.spin_until_future_complete(node, future, timeout_sec=10)
    res = future.result() if future.done() else None
    if res is None or not res.accepted or not res.request_id:
        fail(f"Run live: want accepted with a request id, got {res}")
        return 1
    rid = res.request_id
    ok(f"Run live accepted, request_id {rid}")

    def mine():
        return [(m.step, m.state) for m in log if m.request_id == rid]

    want = [("a", STARTED), ("a", DONE)]
    spin_until(node, lambda: len(mine()) >= 2, 5)
    took = time.monotonic() - sent
    spin_until(node, lambda: False, 1)
    if mine() == want:
        ok(f"~/action_log for {rid}: a STARTED, a DONE in {took:.1f} s; rt is not part of the request")
    else:
        fail(f"~/action_log for {rid}: want {want} within 5 s (Run does not wait for rt), got {mine()}")

    to_rt = [(c.request_id, c.mode) for c in commands if c.step == "rt" and c.request_id != CONT]
    if to_rt:
        fail(f"Run commanded the realtime step: {to_rt}")
    else:
        ok("Run sends no StepCommand to the realtime step")

    got = [d for d in a_seen if d.startswith(f"{rid}|")]
    m = re.fullmatch(rf"{re.escape(rid)}\|a\(rt-(\d+);level=-\)", got[0]) if len(got) == 1 else None
    if m and int(m.group(1)) >= newest - 1:
        ok(f"on_request step a got the realtime step's latest data: {got[0]} (newest seen before Run: rt-{newest})")
    else:
        fail(f"{A_OUT}: want one {rid}|a(rt-N;level=-) with N >= {newest - 1} (latest), got {got}")

    with open(os.path.join(out_dir, "request_id"), "w", encoding="utf-8") as f:
        f.write(rid + "\n")

    node.destroy_node()
    rclpy.try_shutdown()
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1]))
