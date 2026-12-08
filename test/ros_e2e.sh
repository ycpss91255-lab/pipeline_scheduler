#!/usr/bin/env bash
# End-to-end acceptance (issue #2, 第二刀): the ros_node-rs example node with
# the integration package (step_node) is directed by a fake scheduler and
# reports its status; the example node without the package (plain_node) is
# not affected. Called by test/ros_rust.sh with ROS and
# pipeline_scheduler_msgs sourced; cwd = repo root; writes under $WS.
# Every process runs under `timeout --kill-after`, so nothing hangs.
set -uo pipefail

WS=${WS:?WS not set}
FIX=test/fixtures/e2e_nodes
OUT=$WS/e2e
BIN=$WS/target/debug
mkdir -p "$OUT"
fails=0
fail() { echo "FAIL: $*"; fails=$((fails + 1)); }
pass() { echo "ok:   $*"; }

if ! cargo build --manifest-path "$FIX/Cargo.toml" --target-dir "$WS/target" \
     >"$OUT/build.log" 2>&1; then
  fail "e2e fixture nodes (step_node, idle_step_node, plain_node) do not build"
  grep -E '^(error|warning: unused)' -A6 "$OUT/build.log" | head -60
  echo "ros_e2e: $fails check(s) failed"
  exit 1
fi
pass "e2e fixture nodes build"

# --- missing parameters: the node does not start and names the parameter ---
# param file for /e2e/step_node without one scheduler.* key
write_params() {  # $1 = key to leave out (step|node|enabled|buffer)
  {
    echo "/e2e/step_node:"
    echo "  ros__parameters:"
    echo "    scheduler:"
    [[ $1 == step ]] || echo "      step: seg_a"
    [[ $1 == node ]] || echo "      node: /e2e/pipeline_scheduler"
    [[ $1 == enabled ]] || { echo "      wiring:"; echo "        enabled: true"; }
    [[ $1 == buffer ]] || echo "      input_buffer: 8"
    echo "    topics: {input: {in: /e2e/m/in}, output: {out: /e2e/m/out}}"
    echo "    processing: {prefix: 'p: '}"
  } >"$OUT/missing_$1.yaml"
}
for key in step node enabled buffer; do
  case $key in
    step) param=scheduler.step ;;
    node) param=scheduler.node ;;
    enabled) param=scheduler.wiring.enabled ;;
    buffer) param=scheduler.input_buffer ;;
  esac
  write_params "$key"
  timeout --kill-after=5s 20s "$BIN/step_node" --ros-args -r __ns:=/e2e \
    --params-file "$OUT/missing_$key.yaml" >"$OUT/missing_$key.log" 2>&1
  rc=$?
  if (( rc != 0 && rc != 124 && rc != 137 )) && grep -qF "$param" "$OUT/missing_$key.log"; then
    pass "missing $param: start fails and names it"
  else
    fail "missing $param: exit=$rc (want a failure naming '$param', not a timeout); output: $(tail -5 "$OUT/missing_$key.log" | tr '\n' ' ')"
  fi
done

# --- nodes + fake scheduler ---------------------------------------------------
pids=()
cleanup() {
  for p in "${pids[@]}"; do kill -INT "$p" 2>/dev/null; done
  sleep 1
  for p in "${pids[@]}"; do kill -KILL "$p" 2>/dev/null; done
  wait 2>/dev/null
}
trap cleanup EXIT

start() {  # $1 = log name, rest = command
  local log=$1; shift
  timeout --kill-after=5s 150s "$@" >"$OUT/$log.log" 2>&1 &
  pids+=($!)
}
start step_node "$BIN/step_node" --ros-args -r __ns:=/e2e \
  --params-file "$FIX/config/step_node.param.yaml"
start step_node_off "$BIN/step_node" --ros-args -r __ns:=/e2e -r __node:=step_node_off \
  --params-file "$FIX/config/step_node.param.yaml"
start idle_step_node "$BIN/idle_step_node" --ros-args -r __ns:=/e2e \
  --params-file "$FIX/config/step_node.param.yaml"
start plain_node "$BIN/plain_node" --ros-args -r __ns:=/e2e \
  --params-file "$FIX/config/plain_node.param.yaml"

if timeout --kill-after=5s 120s python3 test/fixtures/fake_scheduler.py; then
  pass "fake scheduler checks"
else
  fail "fake scheduler checks (see FAIL lines above)"
  for n in step_node step_node_off idle_step_node plain_node; do
    echo "--- $n log (tail)"; tail -15 "$OUT/$n.log"
  done
fi

if (( fails > 0 )); then
  echo "ros_e2e: $fails check(s) failed"
  exit 1
fi
echo "ros_e2e: all checks passed"
