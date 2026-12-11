#!/usr/bin/env python3
import rclpy
from rclpy.qos import DurabilityPolicy, HistoryPolicy, QoSProfile, ReliabilityPolicy
from std_msgs.msg import String

PUB_TOPICS = [
    "/e2e/seg_a/in", "/e2e/seg_b/in", "/e2e/plain/in", "/e2e/rewired/in",
    "/e2e/seg_a/out", "/e2e/seg_b/out", "/e2e/plain/out",
    "/e2e/chain/a/out", "/e2e/chain/b/out", "/e2e_ext/prompt",
]
SUB_TOPICS = [
    "/e2e/seg_a/in", "/e2e/seg_b/in", "/e2e/plain/in", "/e2e/rewired/in",
    "/e2e_unwired/a/in", "/e2e_unwired/b/in",
]


def main():
    rclpy.init()
    node = rclpy.create_node("pipeline_scheduler", namespace="/e2e")
    qos = QoSProfile(
        reliability=ReliabilityPolicy.RELIABLE,
        durability=DurabilityPolicy.VOLATILE,
        history=HistoryPolicy.KEEP_LAST,
        depth=10,
    )
    pubs = [node.create_publisher(String, t, qos) for t in PUB_TOPICS]
    for t in SUB_TOPICS:
        node.create_subscription(String, t, lambda m: None, qos)
    node.create_timer(0.1, lambda: [p.publish(String(data="interference")) for p in pubs])
    print("interferer: publishing", flush=True)
    rclpy.spin(node)


if __name__ == "__main__":
    main()
