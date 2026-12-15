#!/usr/bin/env bash
set -uo pipefail

WS=$PWD/.ros_ws
FIX=$PWD/test/fixtures/sched_e2e
OUT=$WS/sched_realtime
BIN=$WS/target/debug
export ROS_NODE_READY_DIR=$OUT/ready
READY=$ROS_NODE_READY_DIR/rte.pipeline_scheduler

fails=0
fail() { echo "FAIL: $*"; fails=$((fails + 1)); }
pass() { echo "ok:   $*"; }
finish() {
  if ((fails > 0)); then
    echo "scheduler_realtime: $fails check(s) failed"
    exit 1
  fi
  echo "scheduler_realtime: all checks passed"
  exit 0
}

pids=()
cleanup() {
  for p in "${pids[@]}"; do pkill -INT -P "$p" 2>/dev/null; done
  sleep 1
  for p in "${pids[@]}"; do pkill -KILL -P "$p" 2>/dev/null; kill -KILL "$p" 2>/dev/null; done
  wait 2>/dev/null
}
trap cleanup EXIT

start() {
  local log=$1; shift
  timeout --kill-after=5s 150s "$@" >"$OUT/$log.log" 2>&1 &
  pids+=($!)
}

wait_for() {
  local end=$((SECONDS + $1)); shift
  until "$@"; do
    ((SECONDS >= end)) && return 1
    sleep 0.2
  done
}

exited() { [[ ! -d /proc/$1 ]] || grep -q '^State:[[:space:]]*Z' "/proc/$1/status" 2>/dev/null; }

show_logs() {
  for n in scheduler fake_rt fake_a driver; do
    echo "--- $n log (tail)"; tail -15 "$OUT/$n.log" 2>/dev/null
  done
}

rm -rf "$OUT"
mkdir -p "$OUT" "$ROS_NODE_READY_DIR"

if ! cargo build --manifest-path ros/Cargo.toml --target-dir "$WS/target" --bin pipeline_scheduler \
     >"$OUT/build_ros.log" 2>&1; then
  fail "scheduler node (ros/) does not build"; tail -30 "$OUT/build_ros.log"
  finish
fi
if ! cargo build --manifest-path "$FIX/Cargo.toml" --target-dir "$WS/target" >"$OUT/build.log" 2>&1; then
  fail "fake module nodes (fake_rt, fake_a) do not build"
  grep -E '^(error|warning: unused)' -A6 "$OUT/build.log" | head -60
  finish
fi
pass "scheduler node and fake module nodes build"

start_rt() {
  start fake_rt "$BIN/fake_rt" --ros-args -r __ns:=/rte --params-file "$FIX/config/fakes_rt.param.yaml"
}
if [[ ${LATE_RT:-0} != 1 ]]; then
  start_rt
fi
start fake_a "$BIN/fake_a" --ros-args -r __ns:=/rte --params-file "$FIX/config/fakes_rt.param.yaml"

timeout --kill-after=5s 120s python3 "$FIX/driver_rt.py" "$OUT" >"$OUT/driver.log" 2>&1 &
driver=$!
pids+=("$driver")
if ! wait_for 40 test -f "$OUT/driver_ready"; then
  fail "driver did not see expected fake nodes within 40 s"; show_logs
  finish
fi

cat >"$OUT/scheduler.yaml" <<YAML
/**:
  ros__parameters:
    pipelines:
      configs: ["$FIX/config/realtime.toml"]
    action_log:
      path: $OUT/action_log.jsonl
    scheduler:
      tick_ms: 50
YAML
timeout --kill-after=5s 120s "$BIN/pipeline_scheduler" --ros-args -r __ns:=/rte --params-file "$OUT/scheduler.yaml" \
  >"$OUT/scheduler.log" 2>&1 &
sched=$!
pids+=("$sched")
if wait_for 30 test -f "$READY"; then
  pass "scheduler ready (/rte/pipeline_scheduler) with realtime step rt and on_request step a"
else
  fail "scheduler not ready within 30 s"; show_logs
  finish
fi

if [[ ${LATE_RT:-0} == 1 ]]; then
  if ! wait_for 12 test -f "$OUT/first_continuous"; then
    fail "driver did not observe CONTINUOUS before fake_rt startup"; show_logs
    finish
  fi
  pass "driver received CONTINUOUS continuous-rt before fake_rt subscribed"
  start_rt
fi

if wait_for 20 grep -qxF "fake_rt: continuous continuous-rt" "$OUT/fake_rt.log"; then
  pass "realtime step rt got CONTINUOUS (request_id continuous-rt) after startup"
else
  fail "fake_rt did not get CONTINUOUS continuous-rt within 20 s"; show_logs
  finish
fi

wait_for 60 test -f "$OUT/request_id"
pkill -INT -P "$sched" || fail "first SIGINT did not reach the scheduler"
sleep 0.05
pkill -INT -P "$sched" || fail "second SIGINT did not reach the scheduler"
if wait_for 20 exited "$sched"; then
  wait "$sched"
  status=$?
  if ((status == 0)) && [[ ! -e $READY ]]; then
    pass "two SIGINTs: scheduler exits 0 and removes its ready file"
  else
    fail "two SIGINTs: expected exit 0 and no ready file, got exit $status, ready file $([[ -e $READY ]] && echo present || echo absent)"
  fi
else
  fail "scheduler still running 20 s after two SIGINTs"
fi

wait "$driver"
driver_status=$?
sed 's/^/  driver | /' "$OUT/driver.log"
if ((driver_status == 0)); then
  pass "driver checks (rt publishes without Run, Run does not wait for rt, a gets rt's latest data)"
else
  fail "driver checks (see driver FAIL lines above)"; show_logs
fi

if grep -qxF "fake_rt: stop continuous-rt" "$OUT/fake_rt.log"; then
  pass "realtime step rt got STOP (request_id continuous-rt) when the scheduler shut down"
else
  fail "fake_rt did not get STOP for continuous-rt at shutdown"; tail -5 "$OUT/fake_rt.log"
fi
if grep -q "^fake_rt: once" "$OUT/fake_rt.log"; then
  fail "realtime step rt got a once command"; grep "^fake_rt: once" "$OUT/fake_rt.log"
else
  pass "realtime step rt got no once command"
fi

if python3 - "$OUT/action_log.jsonl" <<'PY'
import json, sys
recs = [json.loads(l) for l in open(sys.argv[1]) if l.strip()]
got = [(r["pipeline"], r["step"], r["state"]) for r in recs if r["request_id"] == "continuous-rt"]
assert got[:1] == [("live", "rt", "STARTED")], got
assert all(p == "live" and s == "rt" for p, s, _ in got), got
PY
then
  pass "JSON Lines file: continuous-rt rt STARTED with pipeline live"
else
  fail "JSON Lines file: no continuous-rt rt STARTED with pipeline live"; sed 's/^/  | /' "$OUT/action_log.jsonl" 2>/dev/null | tail -8
fi

finish
