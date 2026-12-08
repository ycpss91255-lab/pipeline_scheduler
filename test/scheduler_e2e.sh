#!/usr/bin/env bash
# Integration test (issue #1 acceptance): the real scheduler node (ros/)
# directs two fake module nodes made with the integration package
# (test/fixtures/sched_e2e: fake_a = step a, fake_b = step b) through one
# request a -> b. Separate processes in one container (starting containers
# belongs to multi_run, D7).
#
# Called by test/ros_rust.sh with ROS and pipeline_scheduler_msgs sourced;
# cwd = repo root; writes under .ros_ws/. Every process runs under
# `timeout --kill-after`.
set -uo pipefail

WS=$PWD/.ros_ws
FIX=$PWD/test/fixtures/sched_e2e
OUT=$WS/sched_e2e
BIN=$WS/target/debug
export ROS_NODE_READY_DIR=$OUT/ready
READY=$ROS_NODE_READY_DIR/e2e.pipeline_scheduler

fails=0
fail() { echo "FAIL: $*"; fails=$((fails + 1)); }
pass() { echo "ok:   $*"; }
finish() {
  if ((fails > 0)); then
    echo "scheduler_e2e: $fails check(s) failed"
    exit 1
  fi
  echo "scheduler_e2e: all checks passed"
  exit 0
}

pids=()
# pids are the `timeout` wrappers: SIGINT is forwarded to the node, but a
# SIGKILL would only kill the wrapper, so its child is killed first.
cleanup() {
  for p in "${pids[@]}"; do kill -INT "$p" 2>/dev/null; done
  sleep 1
  for p in "${pids[@]}"; do pkill -KILL -P "$p" 2>/dev/null; kill -KILL "$p" 2>/dev/null; done
  wait 2>/dev/null
}
trap cleanup EXIT

start() {  # $1 = log name, rest = command
  local log=$1; shift
  timeout --kill-after=5s 150s "$@" >"$OUT/$log.log" 2>&1 &
  pids+=($!)
}

show_logs() {
  for n in scheduler fake_a fake_b; do
    echo "--- $n log (tail)"; tail -15 "$OUT/$n.log" 2>/dev/null
  done
}

rm -rf "$OUT"
mkdir -p "$OUT" "$ROS_NODE_READY_DIR"

# ---- build ----
if [[ ! -f ros/Cargo.toml ]]; then
  fail "ros/Cargo.toml missing (scheduler node)"
  finish
fi
if ! cargo build --manifest-path ros/Cargo.toml --target-dir "$WS/target" --bin pipeline_scheduler \
     >"$OUT/build_ros.log" 2>&1; then
  fail "scheduler node (ros/) does not build"; tail -30 "$OUT/build_ros.log"
  finish
fi
if ! cargo build --manifest-path "$FIX/Cargo.toml" --target-dir "$WS/target" >"$OUT/build.log" 2>&1; then
  fail "fake module nodes (fake_a, fake_b) do not build"
  grep -E '^(error|warning: unused)' -A6 "$OUT/build.log" | head -60
  finish
fi
pass "scheduler node and fake module nodes build"

# ---- scheduler ----
cat >"$OUT/scheduler.yaml" <<EOF
/**:
  ros__parameters:
    pipelines:
      configs: ["$FIX/config/chain.toml"]
    action_log:
      path: $OUT/action_log.jsonl
    scheduler:
      tick_ms: 50
EOF
start scheduler "$BIN/pipeline_scheduler" --ros-args -r __ns:=/e2e --params-file "$OUT/scheduler.yaml"
end=$((SECONDS + 30))
until [[ -f $READY ]] || ((SECONDS >= end)); do sleep 0.2; done
if [[ -f $READY ]]; then
  pass "scheduler ready (/e2e/pipeline_scheduler)"
else
  fail "scheduler not ready within 30 s"; show_logs
  finish
fi

# ---- fake modules (started after the scheduler: Wiring is transient local) ----
start fake_a "$BIN/fake_a" --ros-args -r __ns:=/e2e --params-file "$FIX/config/fakes.param.yaml"
start fake_b "$BIN/fake_b" --ros-args -r __ns:=/e2e --params-file "$FIX/config/fakes.param.yaml"

if timeout --kill-after=5s 90s python3 "$FIX/driver.py" "$OUT/request_id" "$OUT/request_id_detail"; then
  pass "driver checks (Run, action_log topic, data on announced topics, D44)"
else
  fail "driver checks (see FAIL lines above)"; show_logs
fi

rid=$(cat "$OUT/request_id" 2>/dev/null)
if [[ -z $rid ]]; then
  fail "no request id"
  finish
fi

# ---- JSON Lines action log ----
if python3 - "$OUT/action_log.jsonl" "$rid" <<'EOF'
import json, sys
path, rid = sys.argv[1:]
recs = [json.loads(l) for l in open(path) if l.strip()]
got = [(r["pipeline"], r["step"], r["state"]) for r in recs if r["request_id"] == rid]
want = [("chain", "a", "STARTED"), ("chain", "a", "DONE"), ("chain", "b", "STARTED"), ("chain", "b", "DONE")]
assert got == want, got
EOF
then
  pass "JSON Lines file: a STARTED, a DONE, b STARTED, b DONE"
else
  fail "JSON Lines file records for $rid differ"; sed 's/^/  | /' "$OUT/action_log.jsonl" 2>/dev/null | tail -8
fi

# DONE with a detail: the a DONE record keeps it (done_with), b DONE has none.
rid3=$(cat "$OUT/request_id_detail" 2>/dev/null)
if [[ -z $rid3 ]]; then
  fail "no request id for the done_detail run"
elif python3 - "$OUT/action_log.jsonl" "$rid3" <<'EOF'
import json, sys
path, rid = sys.argv[1:]
recs = [json.loads(l) for l in open(path) if l.strip()]
got = [(r["step"], r["state"], r.get("detail")) for r in recs
       if r["request_id"] == rid and r["state"] == "DONE"]
want = [("a", "DONE", "skipped: x"), ("b", "DONE", "")]
assert got == want, got
EOF
then
  pass "JSON Lines file: a DONE detail 'skipped: x', b DONE detail ''"
else
  fail "JSON Lines file: a DONE for $rid3 lacks detail 'skipped: x'"; sed 's/^/  | /' "$OUT/action_log.jsonl" 2>/dev/null | tail -8
fi

# ---- what the fake modules saw ----
if grep -qxF "fake_a: $rid params=level=3 in=hello out=a(hello;level=3)" "$OUT/fake_a.log"; then
  pass "a got the command with Run.params level=3 and the external input"
else
  fail "fake_a did not report level=3 / external input for $rid"; tail -5 "$OUT/fake_a.log"
fi
if grep -qxF "fake_b: $rid params=level=3 in=a(hello;level=3) out=b(a(hello;level=3))" "$OUT/fake_b.log"; then
  pass "b got a's output over the wire and processed it"
else
  fail "fake_b did not process a's output for $rid"; tail -5 "$OUT/fake_b.log"
fi

finish
