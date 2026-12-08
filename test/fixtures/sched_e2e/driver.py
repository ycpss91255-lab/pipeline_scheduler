#!/usr/bin/env python3
"""Driver of the scheduler integration test (test/scheduler_e2e.sh).

The real scheduler node runs as /e2e/pipeline_scheduler with config/chain.toml;
fake_a (step a) and fake_b (step b) run as /e2e/fake_a and /e2e/fake_b.

  driver.py <request_id_file> <detail_request_id_file>

1. Publishes "hello" on the external input /e2e_ext/prompt (every 0.2 s).
2. Waits until the Wiring announcement took effect: fake_a publishes on
   /e2e/chain/a/out, fake_b subscribes it, fake_a subscribes /e2e_ext/prompt.
3. Calls /e2e/pipeline_scheduler/run (pipeline chain, params level=3) and
   writes the request id to <request_id_file>.
4. Checks ~/action_log (a STARTED, a DONE, b STARTED, b DONE), the data on
   the announced topics (`<request_id>|<payload>` between steps), nothing on
   the layers 1-3 topics, and that the scheduler neither publishes nor
   subscribes any data topic (D44).
5. StepCommand.timeout_ms = min(step timeout_ms, request time left): a gets
   the pipeline's 10000 (no step timeout, deadline_ms 0), b its own 5000.
6. Command before data: a second Run with delay_out_ms=1500 makes fake_a
   publish 1.5 s after its DONE, so b is commanded before its input
   arrives; the integration package waits for it and b still ends DONE.
7. DONE with a detail: a third Run with done_detail="skipped: x" makes
   fake_a end with StepRequest::done_with; ~/action_log's a DONE carries
   that detail (its id goes to <detail_request_id_file> for the JSON Lines
   check).

Prints `ok:` / `FAIL:` lines; exit 1 if any check failed.
"""

import sys
import time

import rclpy
from rclpy.qos import DurabilityPolicy, HistoryPolicy, QoSProfile, ReliabilityPolicy

from diagnostic_msgs.msg import KeyValue
from pipeline_scheduler_msgs.msg import StepCommand, StepStatus
from pipeline_scheduler_msgs.srv import Run
from std_msgs.msg import String

SCHED = "/e2e/pipeline_scheduler"
EXT = "/e2e_ext/prompt"
A_OUT = "/e2e/chain/a/out"
B_OUT = "/e2e/chain/b/out"
UNWIRED = ["/e2e_unwired/a/in", "/e2e_unwired/a/out", "/e2e_unwired/b/in", "/e2e_unwired/b/out"]
WANT_A = "a(hello;level=3)"
WANT_B = f"b({WANT_A})"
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


def node_names(infos):
    return sorted(i.node_name for i in infos)


def main(rid_file, detail_rid_file):
    rclpy.init()
    node = rclpy.create_node("e2e_driver")

    ext = node.create_publisher(String, EXT, qos(10))
    node.create_timer(0.2, lambda: ext.publish(String(data="hello")))

    seen = {t: [] for t in [A_OUT, B_OUT] + UNWIRED}
    for topic in seen:
        node.create_subscription(String, topic, lambda m, t=topic: seen[t].append(m.data), qos(10))
    log = []
    node.create_subscription(StepStatus, f"{SCHED}/action_log", log.append, qos(100))
    commands = []
    node.create_subscription(StepCommand, f"{SCHED}/step_command", commands.append, qos(10))

    # 2. Wiring in effect
    def wired():
        return (
            "fake_a" in node_names(node.get_publishers_info_by_topic(A_OUT))
            and "fake_b" in node_names(node.get_subscriptions_info_by_topic(A_OUT))
            and "fake_a" in node_names(node.get_subscriptions_info_by_topic(EXT))
            and "fake_b" in node_names(node.get_publishers_info_by_topic(B_OUT))
        )

    if spin_until(node, wired, 30):
        ok("Wiring took effect: a.in <- /e2e_ext/prompt, a.out -> /e2e/chain/a/out -> b.in, b.out -> /e2e/chain/b/out")
    else:
        fail("Wiring did not take effect within 30 s (fake nodes not on the announced topics)")
        for t in [EXT, A_OUT, B_OUT]:
            print(f"  {t}: pub={node_names(node.get_publishers_info_by_topic(t))} "
                  f"sub={node_names(node.get_subscriptions_info_by_topic(t))}")
        return 1
    spin_until(node, lambda: False, 2)  # discovery settles; fake_a gets "hello"

    # 3. Run
    client = node.create_client(Run, f"{SCHED}/run")
    if not client.wait_for_service(timeout_sec=10):
        fail(f"{SCHED}/run not available")
        return 1
    # wait_for_service only sees the request side; let the response side match too.
    spin_until(node, lambda: False, 0.5)

    def run(params):
        future = client.call_async(Run.Request(pipeline="chain", deadline_ms=0,
                                               params=[KeyValue(key=k, value=v) for k, v in params]))
        rclpy.spin_until_future_complete(node, future, timeout_sec=10)
        res = future.result() if future.done() else None
        if res is None or not res.accepted or not res.request_id:
            fail(f"Run chain {params}: want accepted with a request id, got {res}")
            return None
        return res.request_id

    rid = run([("level", "3")])
    if rid is None:
        return 1
    with open(rid_file, "w", encoding="utf-8") as f:
        f.write(rid + "\n")
    ok(f"Run accepted, request_id {rid}")

    # 4. checks
    def mine(r=None):
        r = r or rid
        return [(m.step, m.state) for m in log if m.request_id == r]

    spin_until(node, lambda: len(mine()) >= 4, 15)
    spin_until(node, lambda: False, 1)  # nothing extra arrives
    want = [("a", STARTED), ("a", DONE), ("b", STARTED), ("b", DONE)]
    if mine() == want:
        ok("~/action_log: a STARTED, a DONE, b STARTED, b DONE")
    else:
        fail(f"~/action_log for {rid}: want {want}, got {mine()}")

    if f"{rid}|{WANT_A}" in seen[A_OUT]:
        ok(f"a's output on the announced topic {A_OUT}: {rid}|{WANT_A}")
    else:
        fail(f"{A_OUT}: want {rid}|{WANT_A!r}, got {seen[A_OUT]}")
    if f"{rid}|{WANT_B}" in seen[B_OUT]:
        ok(f"b processed a's output, on {B_OUT}: {rid}|{WANT_B}")
    else:
        fail(f"{B_OUT}: want {rid}|{WANT_B!r}, got {seen[B_OUT]}")

    # 5. StepCommand.timeout_ms
    got = {c.step: c.timeout_ms for c in commands if c.request_id == rid}
    if got == {"a": 10000, "b": 5000}:
        ok("StepCommand.timeout_ms: a 10000 (request time), b 5000 (its own timeout_ms)")
    else:
        fail(f"StepCommand.timeout_ms for {rid}: want {{'a': 10000, 'b': 5000}}, got {got}")
    noisy = {t: v for t, v in seen.items() if t in UNWIRED and v}
    if noisy:
        fail(f"data on layers 1-3 topics (Wiring not used): {noisy}")
    else:
        ok("nothing on the layers 1-3 topics")

    # D44: the scheduler does not touch data
    touched = [
        t for t in [EXT, A_OUT, B_OUT]
        if "pipeline_scheduler" in node_names(node.get_publishers_info_by_topic(t))
        + node_names(node.get_subscriptions_info_by_topic(t))
    ]
    if touched:
        fail(f"scheduler publishes or subscribes data topics {touched} (D44)")
    else:
        ok("scheduler is on no data topic (D44)")

    # 6. command before data: a's output reaches b 1.5 s after b's command
    rid2 = run([("level", "3"), ("delay_out_ms", "1500")])
    if rid2 is not None:
        spin_until(node, lambda: len(mine(rid2)) >= 4, 15)
        spin_until(node, lambda: False, 0.5)
        recs = [m for m in log if m.request_id == rid2]
        got = [(m.step, m.state) for m in recs]
        b_done = [m for m in recs if m.step == "b" and m.state == DONE]
        if got == want and b_done and b_done[0].duration_ms >= 1000 \
                and f"{rid2}|{WANT_B}" in seen[B_OUT]:
            ok("command before data: b waits for its input (>= 1 s) and ends DONE with the right data")
        else:
            fail(f"command before data ({rid2}): want {want} with b DONE after >= 1000 ms and "
                 f"{rid2}|{WANT_B} on {B_OUT}; got {[(m.step, m.state, m.detail, m.duration_ms) for m in recs]} "
                 f"b.out={seen[B_OUT]}")

    # 7. DONE with a detail (some items skipped)
    rid3 = run([("level", "3"), ("done_detail", "skipped: x")])
    if rid3 is not None:
        with open(detail_rid_file, "w", encoding="utf-8") as f:
            f.write(rid3 + "\n")
        spin_until(node, lambda: len(mine(rid3)) >= 4, 15)
        spin_until(node, lambda: False, 0.5)
        recs = [m for m in log if m.request_id == rid3]
        a_done = [m.detail for m in recs if m.step == "a" and m.state == DONE]
        b_done = [m.detail for m in recs if m.step == "b" and m.state == DONE]
        if mine(rid3) == want and a_done == ["skipped: x"] and b_done == [""]:
            ok("~/action_log: a DONE with detail 'skipped: x' (done_with), b DONE without detail")
        else:
            fail(f"DONE detail ({rid3}): want a DONE detail 'skipped: x', b DONE detail ''; got "
                 f"{[(m.step, m.state, m.detail) for m in recs]}")

    node.destroy_node()
    rclpy.try_shutdown()
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1], sys.argv[2]))
