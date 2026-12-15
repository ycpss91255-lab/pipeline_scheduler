#!/usr/bin/env bash
set -euo pipefail

mkdir -p .ros_ws
exec 9>.ros_ws/.lock
flock 9
work=$(mktemp -d .ros_ws/ps-e2e-XXXXXXXX)
name=${work##*/}
cleanup() {
  docker rm -f "$name" "$name-build" "$name-compare" >/dev/null 2>&1 || true
  docker network rm "$name" >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT
trap 'echo "E2E FAIL"' ERR
trap 'exit 130' INT TERM

for stage in test runtime; do
  if ! QUIET=1 ./script/local/build.sh "$stage" >"$work/build.log" 2>&1; then
    tail -40 "$work/build.log" >&2
    echo "E2E FAIL"
    exit 1
  fi
done
docker network create "$name" >/dev/null
./script/local/run.sh test --name "$name-build" --network "$name" \
  -e CARGO_HOME=/work/.ros_ws/cargo-home -- bash -ec '
    source /opt/ros/humble/setup.bash
    colcon --log-base .ros_ws/log build --base-paths pipeline_scheduler_msgs \
      --build-base .ros_ws/build --install-base .ros_ws/install >/dev/null
    source .ros_ws/install/setup.bash
    cargo build --quiet --manifest-path test/fixtures/sched_e2e/Cargo.toml \
      --target-dir .ros_ws/target --bin fake_a --bin fake_b
  '
./script/local/run.sh runtime --name "$name" --network "$name" \
  -e ROS_LOG_DIR=/tmp/ros_log -e ROS_NODE_READY_DIR=/tmp/ready \
  -- python3 script/local/e2e_collect.py "$work/actual.json"
trap - ERR
./script/local/run.sh test --name "$name-compare" --network none \
  -- python3 script/local/e2e_compare.py example/expected.toml "$work/actual.json"
