import sys
from pathlib import Path

import rclpy
from diagnostic_msgs.msg import KeyValue
from pipeline_scheduler_msgs.msg import StepStatus
from pipeline_scheduler_msgs.srv import Run
from std_msgs.msg import String

from driver import A_OUT, B_OUT, EXT, SCHED, qos, spin_until


def check(node, before, old_id):
    prompt = node.create_publisher(String, EXT, qos(10))
    node.create_timer(0.2, lambda: prompt.publish(String(data="hello")))
    events = []
    node.create_subscription(StepStatus, f"{SCHED}/action_log",
                             lambda m: events.append((m.request_id, m.step, m.state)), qos(100))
    node.create_subscription(String, A_OUT, lambda m: events.append(m.data), qos(10))
    outputs = []
    node.create_subscription(String, B_OUT, lambda m: outputs.append(m.data), qos(10))
    client = node.create_client(Run, f"{SCHED}/run")
    assert client.wait_for_service(timeout_sec=10), "Run unavailable"
    spin_until(node, lambda: False, 2)

    level = "3" if before else "4"
    params = [KeyValue(key="level", value=level), KeyValue(key="delay_out_ms", value="1500")]
    future = client.call_async(Run.Request(pipeline="chain", params=params,
                                           deadline_ms=500 if before else 6000))
    assert spin_until(node, future.done, 5), "Run did not respond"
    response = future.result()
    assert response.accepted and response.request_id, response
    rid = response.request_id
    if before:
        late = f"{rid}|a(hello;level=3)"
        timeout = (rid, "b", StepStatus.TIMEOUT)
        assert spin_until(node, lambda: late in events, 8), events
        assert timeout in events[:events.index(late)] and not outputs, (events, outputs)
        print(f"ok:   b timed out before {late}")
        old_id.write_text(rid)
    else:
        done = (rid, "b", StepStatus.DONE)
        assert spin_until(node, lambda: outputs and done in events, 8), (events, outputs)
        expected = f"{rid}|b(a(hello;level=4))"
        previous = old_id.read_text()
        assert outputs == [expected] and rid != previous, (
            f"previous request_id={previous}, new request_id={rid}, want {expected}, got {outputs}"
        )


if __name__ == "__main__":
    rclpy.init()
    node = rclpy.create_node("restart_driver")
    try:
        check(node, sys.argv[1] == "before", Path(sys.argv[2]))
    finally:
        node.destroy_node()
        rclpy.try_shutdown()
