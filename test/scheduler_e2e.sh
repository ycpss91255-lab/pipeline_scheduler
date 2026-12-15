#!/usr/bin/env bash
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
cleanup() {
  for p in "${pids[@]}"; do kill -INT "$p" 2>/dev/null; done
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

show_logs() {
  local f
  for f in "$OUT"/scheduler.log "$OUT"/scheduler_restart*.log "$OUT"/fake_a.log "$OUT"/fake_b.log; do
    [[ -f $f ]] || continue
    echo "--- $(basename "$f" .log) log (tail)"; tail -15 "$f"
  done
}

rm -rf "$OUT"
mkdir -p "$OUT" "$ROS_NODE_READY_DIR"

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
sched_starts=0
start_scheduler() {
  local name=scheduler
  ((sched_starts > 0)) && name=scheduler_restart$sched_starts
  sched_starts=$((sched_starts + 1))
  rm -f "$READY"
  start "$name" "$BIN/pipeline_scheduler" --ros-args -r __ns:=/e2e --params-file "$OUT/scheduler.yaml" \
    --log-level "e2e.pipeline_scheduler:=${SCHED_LOG_LEVEL:-info}"
  end=$((SECONDS + 30))
  until [[ -f $READY ]] || ((SECONDS >= end)); do sleep 0.2; done
  if [[ -f $READY ]]; then
    pass "scheduler ready (/e2e/pipeline_scheduler)"
  else
    fail "scheduler not ready within 30 s"; show_logs
    finish
  fi
}

restart_scheduler() {
  local pid=${pids[-1]}
  if ! kill -TERM "$pid" || ! wait "$pid"; then
    fail "scheduler did not exit cleanly on SIGTERM"; show_logs
    finish
  fi
  unset 'pids[-1]'
  start_scheduler
}

start fake_a "$BIN/fake_a" --ros-args -r __ns:=/e2e --params-file "$FIX/config/fakes.param.yaml"
start fake_b "$BIN/fake_b" --ros-args -r __ns:=/e2e --params-file "$FIX/config/fakes.param.yaml"

start_scheduler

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

for phase in before after; do
  restart_scheduler
  if timeout --kill-after=5s 30s python3 -B "$FIX/driver_restart.py" "$phase" "$OUT/old_id"; then
    pass "delayed output $phase scheduler restart"
  else
    fail "delayed output $phase scheduler restart"; show_logs
    break
  fi
done

finish
