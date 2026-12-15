#!/usr/bin/env bash
set -euo pipefail

work=
cleanup() {
  local status=$?
  if [[ -n $work ]]; then
    local name=${work##*/}
    docker rm -f "$name" "$name-build" "$name-compare" >/dev/null 2>&1 || true
    docker network rm "$name" >/dev/null 2>&1 || true
    rm -rf "$work" || { local rc=$?; ((status)) || status=$rc; }
  fi
  if ((status != 0)); then
    echo "E2E FAIL"
  fi
  exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

cd "$(dirname "${BASH_SOURCE[0]}")/../.."
mkdir -p .ros_ws
exec 9>.ros_ws/.lock
flock -n 9 || { echo '另一個程序正在使用 .ros_ws，等待中' >&2 && flock 9; }
work=$(mktemp -d .ros_ws/ps-e2e-XXXXXXXX)
name=${work##*/}

for stage in test runtime; do
  QUIET=1 ./script/local/build.sh "$stage" >"$work/build.log" 2>&1 || {
    status=$?
    tail -40 "$work/build.log" >&2 || true
    exit "$status"
  }
done
docker network create "$name" >/dev/null
./script/local/run.sh test --init --name "$name-build" --network "$name" \
  -e CARGO_HOME=/work/.ros_ws/cargo-home -- bash -ec '
    source /opt/ros/humble/setup.bash
    colcon --log-base .ros_ws/log build --base-paths pipeline_scheduler_msgs \
      --build-base .ros_ws/build --install-base .ros_ws/install >/dev/null
    source .ros_ws/install/setup.bash
    cargo build --quiet --manifest-path test/fixtures/sched_e2e/Cargo.toml \
      --target-dir .ros_ws/target --bin fake_a --bin fake_b
  '
./script/local/run.sh runtime --init --name "$name" --network "$name" \
  -e ROS_LOG_DIR=/tmp/ros_log -e ROS_NODE_READY_DIR=/tmp/ready \
  -- python3 script/local/e2e_collect.py "$work/actual.json"
./script/local/run.sh test --name "$name-compare" --network none \
  -- python3 script/local/e2e_compare.py example/expected.toml "$work/actual.json" | sed '$ { /^E2E FAIL$/d; }'
