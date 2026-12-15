#!/usr/bin/env bash
set -uo pipefail

PKG=pipeline_scheduler_msgs
WS=$PWD/.ros_ws
mkdir -p "$WS"
fails=0
fail() { echo "FAIL: $*"; fails=$((fails + 1)); }
pass() { echo "ok:   $*"; }

missing=()
command -v cargo >/dev/null 2>&1 || missing+=(cargo)
command -v colcon >/dev/null 2>&1 || missing+=(colcon)
[[ -f /opt/ros/humble/setup.bash ]] || missing+=(ros-humble)
if ((${#missing[@]})); then
  echo "FAIL: missing in image: ${missing[*]} (use ghcr.io/ycpss91255-lab/ros_node-rs:main-rust-base)"
  exit 1
fi

set +u
# shellcheck disable=SC1091
source /opt/ros/humble/setup.bash
set -u

if ! colcon --log-base "$WS/log" build --base-paths "$PKG" --packages-select "$PKG" \
     --build-base "$WS/build" --install-base "$WS/install"; then
  echo "FAIL: colcon build of $PKG failed"
  exit 1
fi
set +u
# shellcheck disable=SC1091
source "$WS/install/setup.bash"
set -u

rust_crate="$WS/install/share/$PKG/rust"
[[ -d $rust_crate ]] || rust_crate="$WS/install/$PKG/share/$PKG/rust"
if [[ -f $rust_crate/Cargo.toml ]]; then
  pass "Rust bindings generated ($rust_crate)"
else
  fail "no Rust bindings for $PKG (share/$PKG/rust/Cargo.toml missing)"
fi

consumer="$WS/msgs_rust_consumer"
rm -rf "$consumer"
cp -a test/fixtures/msgs_rust_consumer "$consumer"
expected="cmd=r-000042/seg_a/1/1500ms param=storage_level=2 entry=seg_a.frame->/vision/vision_v1/src/frame status=3/input 'image' has no message/12ms/1796745600"
if out=$(cargo run --quiet --manifest-path "$consumer/Cargo.toml" \
           --target-dir "$WS/target" 2>&1); then
  if [[ $out == "$expected" ]]; then
    pass "use ros_env::$PKG::msg::{StepCommand, StepStatus, Wiring} compiles; params / WiringEntry.step / timeout_ms readable"
  else
    fail "consumer output differs"; echo "  got:      $out"; echo "  expected: $expected"
  fi
else
  fail "consumer crate using ros_env::$PKG does not build/run"; echo "$out" | tail -40
fi

if [[ -f step/Cargo.toml ]]; then
  if cargo test --manifest-path step/Cargo.toml --target-dir "$WS/target" "$@"; then
    pass "cargo test (step)"
  else
    fail "cargo test (step)"
  fi
else
  fail "step/Cargo.toml missing (crate pipeline_scheduler_step)"
fi

if WS=$WS bash test/ros_e2e.sh; then
  pass "end-to-end (test/ros_e2e.sh)"
else
  fail "end-to-end (test/ros_e2e.sh)"
fi

if cargo test --manifest-path ros/Cargo.toml --target-dir "$WS/target" --test shutdown_signals; then
  pass "cargo test (shutdown_signals)"
else
  fail "cargo test (shutdown_signals)"
fi

if bash test/scheduler_node.sh; then
  pass "scheduler node (ros/)"
else
  fail "scheduler node (ros/)"
fi

if bash test/scheduler_e2e.sh; then
  pass "scheduler integration (test/scheduler_e2e.sh)"
else
  fail "scheduler integration (test/scheduler_e2e.sh)"
fi

if bash test/scheduler_realtime.sh; then
  pass "scheduler realtime steps (test/scheduler_realtime.sh)"
else
  fail "scheduler realtime steps (test/scheduler_realtime.sh)"
fi

if LATE_RT=1 bash test/scheduler_realtime.sh; then
  pass "scheduler retries CONTINUOUS for a late realtime subscription"
else
  fail "scheduler retries CONTINUOUS for a late realtime subscription"
fi

if (( fails > 0 )); then
  echo "ros_rust: $fails check(s) failed"
  exit 1
fi
echo "ros_rust: all checks passed"
