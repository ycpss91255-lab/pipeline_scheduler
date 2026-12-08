#!/usr/bin/env bash
# Integration test of the scheduler node (issue #1): crate + ROS package
# `pipeline_scheduler` in ros/ (its own Cargo workspace), executable
# `pipeline_scheduler`.
#
# Runs INSIDE the ros_node-rs rust-base image, called by test/ros_rust.sh
# after pipeline_scheduler_msgs is built and sourced; cwd = repo root.
# Everything is written under .ros_ws/ (gitignored). Every process is
# bounded by `timeout --kill-after`.
#
# Parameters of the node (all in config/pipeline_scheduler.param.yaml, no
# default in code):
#   pipelines.configs  string[]  config.toml paths; each config's [modules]
#                                paths are directories holding module.toml,
#                                relative to that config file; a directory
#                                listed by several configs is loaded once, the
#                                same [module].name in two directories is an error
#   action_log.path    string    JSON Lines action log file (appended)
#   scheduler.tick_ms  integer   period of the timer that advances deadlines
# The node runs as /vision/pipeline_scheduler, so its endpoints are
# /vision/pipeline_scheduler/{run,step_command,step_status,action_log,wiring}
# and generated topics start with /vision.
set -uo pipefail

WS=$PWD/.ros_ws
T=$WS/scheduler_node
FIX=$PWD/test/fixtures/scheduler_node
BIN=$WS/target/debug/pipeline_scheduler
NS=/vision
SCHED=$NS/pipeline_scheduler
export ROS_NODE_READY_DIR=$T/ready
READY=$ROS_NODE_READY_DIR/vision.pipeline_scheduler

fails=0
fail() { echo "FAIL: $*"; fails=$((fails + 1)); }
pass() { echo "ok:   $*"; }
finish() {
  if ((fails > 0)); then
    echo "scheduler_node: $fails check(s) failed"
    exit 1
  fi
  echo "scheduler_node: all checks passed"
  exit 0
}

pids=()
cleanup() {
  for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done
  wait 2>/dev/null
}
trap cleanup EXIT

probe() { timeout --kill-after=5 20 python3 "$FIX/probe.py" "$@"; }

# wait_for <seconds> <command...>: poll until the command succeeds.
wait_for() {
  local end=$((SECONDS + $1)); shift
  until "$@"; do
    ((SECONDS >= end)) && return 1
    sleep 0.2
  done
}

lines_at_least() { [[ -f $1 ]] && (($(wc -l <"$1") >= $2)); }

# params_file <out> <configs (yaml list)> [with_log=1]
params_file() {
  {
    echo "/**:"
    echo "  ros__parameters:"
    echo "    pipelines:"
    echo "      configs: $2"
    if [[ ${3:-1} == 1 ]]; then
      echo "    action_log:"
      echo "      path: $T/action_log.jsonl"
    fi
    echo "    scheduler:"
    echo "      tick_ms: 50"
  } >"$1"
}

# start_node <params file> <stderr file>: run the node in the background.
start_node() {
  timeout --kill-after=5 120 "$BIN" --ros-args -r __ns:=$NS --params-file "$1" 2>"$2" &
  node_pid=$!
  pids+=("$node_pid")
}

# run_to_exit <seconds> <params file> <stderr file>: exit status of a node
# expected to stop by itself (124 = still running at the limit).
run_to_exit() {
  timeout --kill-after=5 "$1" "$BIN" --ros-args -r __ns:=$NS --params-file "$2" >/dev/null 2>"$3"
}

rm -rf "$T"
mkdir -p "$T" "$ROS_NODE_READY_DIR"

# ---- build ----
if [[ ! -f ros/Cargo.toml ]]; then
  fail "ros/Cargo.toml missing (crate + ROS package pipeline_scheduler)"
  finish
fi
if ! cargo build --manifest-path ros/Cargo.toml --target-dir "$WS/target" --bin pipeline_scheduler; then
  fail "cargo build of ros/ (bin pipeline_scheduler)"
  finish
fi
pass "build ros/ -> pipeline_scheduler"

# ---- repo parameter file and schema ----
if python3 - <<'EOF'
import json, sys, yaml
p = yaml.safe_load(open("config/pipeline_scheduler.param.yaml"))["/**"]["ros__parameters"]
assert isinstance(p["pipelines"]["configs"], list), "pipelines.configs"
assert isinstance(p["action_log"]["path"], str), "action_log.path"
assert isinstance(p["scheduler"]["tick_ms"], int), "scheduler.tick_ms"
text = open("schema/pipeline_scheduler.schema.json").read()
json.loads(text)
for key in ("configs", "action_log", "tick_ms"):
    assert key in text, f"schema lacks {key}"
EOF
then
  pass "config/pipeline_scheduler.param.yaml has pipelines.configs, action_log.path, scheduler.tick_ms; schema names them"
else
  fail "config/pipeline_scheduler.param.yaml / schema/pipeline_scheduler.schema.json missing or incomplete"
fi

# ---- missing parameter ----
params_file "$T/no_log.yaml" "[\"$FIX/chain.toml\"]" 0
run_to_exit 20 "$T/no_log.yaml" "$T/no_log.err"
status=$?
if ((status != 0 && status != 124)) && grep -q "action_log.path" "$T/no_log.err"; then
  pass "missing action_log.path: exit $status, stderr names the parameter"
else
  fail "missing action_log.path: want non-zero exit naming the parameter (got $status)"
  sed 's/^/  | /' "$T/no_log.err" | tail -5
fi

# ---- invalid config ----
params_file "$T/broken.yaml" "[\"$FIX/chain.toml\", \"$FIX/broken.toml\"]"
run_to_exit 20 "$T/broken.yaml" "$T/broken.err"
status=$?
if ((status != 0 && status != 124)) && grep -q "ghost" "$T/broken.err" && grep -q "b.in" "$T/broken.err" \
   && grep -q "broken" "$T/broken.err"; then
  pass "invalid config: exit $status, stderr lists every error with its pipeline"
else
  fail "invalid config: want non-zero exit listing the unknown step 'ghost' and unconnected b.in of 'broken' (got $status)"
  sed 's/^/  | /' "$T/broken.err" | tail -5
fi
if [[ -e $READY ]]; then
  fail "invalid config: ready file left behind"
  rm -f "$READY"
fi

# ---- same module name in two directories ----
params_file "$T/dup.yaml" "[\"$FIX/chain.toml\", \"$FIX/dup.toml\"]"
run_to_exit 20 "$T/dup.yaml" "$T/dup.err"
status=$?
if ((status != 0 && status != 124)) && grep -q "fake_src" "$T/dup.err" \
   && grep -q "modules/fake_src" "$T/dup.err" && grep -q "modules_other/fake_src" "$T/dup.err"; then
  pass "same [module].name in two directories: exit $status, stderr lists both paths"
else
  fail "same [module].name in two directories: want non-zero exit listing both paths (got $status)"
  sed 's/^/  | /' "$T/dup.err" | tail -5
fi
if [[ -e $READY ]]; then
  fail "duplicate module: ready file left behind"
  rm -f "$READY"
fi

# ---- running node ----
# chain.toml and slow.toml list the same module directories: loaded once, no error.
params_file "$T/ok.yaml" "[\"$FIX/chain.toml\", \"$FIX/slow.toml\"]"
start_node "$T/ok.yaml" "$T/node.err"
if ! wait_for 30 test -f "$READY"; then
  fail "node not ready within 30 s ($READY)"
  sed 's/^/  | /' "$T/node.err" | tail -10
  finish
fi
pass "node ready file $READY"

# fake module answers a, b and s2 (never s1); recorder listens to action_log
timeout --kill-after=5 90 python3 "$FIX/probe.py" fake "$SCHED" a,b,s2 "$T/commands" "$T/fake.ready" &
pids+=("$!")
timeout --kill-after=5 90 python3 "$FIX/probe.py" record "$SCHED" "$T/topic_log" "$T/record.ready" &
pids+=("$!")
# each probe writes its ready file only once connected to the scheduler
# (at most 15 s), so no fixed discovery sleep is needed
wait_for 20 test -f "$T/fake.ready" -a -f "$T/record.ready" || fail "probes did not connect to $SCHED"

# wiring (transient local, published once at start)
if wiring=$(probe wiring "$SCHED"); then
  if grep -qx "a out $NS/chain/a/out" <<<"$wiring" && grep -qx "b in $NS/chain/a/out" <<<"$wiring" \
     && grep -qx "b out $NS/chain/b/out" <<<"$wiring" && grep -qx "s2 in $NS/slow/s1/out" <<<"$wiring"; then
    pass "~/wiring: full table of every pipeline under $NS"
  else
    fail "~/wiring table differs"; sed 's/^/  | /' <<<"$wiring"
  fi
else
  fail "no message on $SCHED/wiring (transient local)"
fi

# unknown pipeline
out=$(probe run "$SCHED" nope)
if [[ $out == "accepted=False request_id= reason="*nope* ]]; then
  pass "unknown pipeline: accepted=false, reason names it"
else
  fail "unknown pipeline: got '$out'"
fi

# undeclared request param
out=$(probe run "$SCHED" chain colour=red)
if [[ $out == "accepted=False request_id= reason="*colour* ]]; then
  pass "undeclared param: accepted=false, reason names the key"
else
  fail "undeclared param: got '$out'"
fi

# a -> b
out=$(probe run "$SCHED" chain level=3)
rid=$(sed -n 's/^accepted=True request_id=\([^ ]\+\) reason=$/\1/p' <<<"$out")
if [[ -n $rid ]]; then
  pass "Run chain: accepted, request_id $rid"
else
  fail "Run chain: got '$out'"
fi
json_lines() { [[ -f $T/action_log.jsonl ]] && (($(grep -c "\"request_id\":\"$rid\"" "$T/action_log.jsonl") >= $1)); }
wait_for 10 json_lines 4
sleep 0.5
if [[ -n $rid ]] && [[ $(grep "^$rid " "$T/commands" 2>/dev/null) == "$rid a 1 level=3"$'\n'"$rid b 1 level=3" ]]; then
  pass "a then b commanded (mode ONCE, params forwarded)"
else
  fail "commands for $rid differ:"; sed 's/^/  | /' "$T/commands" 2>/dev/null
fi
got=$(grep "^$rid " "$T/topic_log" 2>/dev/null | cut -d' ' -f1-3)
if [[ -n $rid ]] && [[ $got == "$rid a 1"$'\n'"$rid a 2"$'\n'"$rid b 1"$'\n'"$rid b 2" ]]; then
  pass "~/action_log: 4 records (a STARTED, a DONE, b STARTED, b DONE)"
else
  fail "~/action_log records for $rid differ:"; sed 's/^/  | /' <<<"$got"
fi
if [[ -n $rid ]] && python3 - "$T/action_log.jsonl" "$rid" <<'EOF'
import json, sys
path, rid = sys.argv[1:]
recs = [json.loads(l) for l in open(path) if l.strip()]
recs = [r for r in recs if r["request_id"] == rid]
got = [(r["pipeline"], r["step"], r["state"]) for r in recs]
want = [("chain", "a", "STARTED"), ("chain", "a", "DONE"), ("chain", "b", "STARTED"), ("chain", "b", "DONE")]
assert got == want, got
for r in recs:
    assert isinstance(r["duration_ms"], int) and isinstance(r["detail"], str), r
    assert r["stamp"]["sec"] > 0 and 0 <= r["stamp"]["nanosec"] < 10**9, r
EOF
then
  pass "JSON Lines file: 4 records with pipeline, state, duration_ms, detail, stamp"
else
  fail "JSON Lines file records for $rid differ"; sed 's/^/  | /' "$T/action_log.jsonl" 2>/dev/null | tail -8
fi

# timeout: nobody answers s1 (slow.toml timeout_ms = 1000)
out=$(probe run "$SCHED" slow)
rid=$(sed -n 's/^accepted=True request_id=\([^ ]\+\) reason=$/\1/p' <<<"$out")
[[ -n $rid ]] || fail "Run slow: got '$out'"
wait_for 10 json_lines 2
sleep 0.5
got=$(grep "^$rid " "$T/topic_log" 2>/dev/null | cut -d' ' -f1-3)
if [[ -n $rid ]] && [[ $got == "$rid s1 4"$'\n'"$rid s2 5" ]]; then
  pass "timeout: ~/action_log has s1 TIMEOUT, s2 SKIPPED"
else
  fail "timeout: ~/action_log records for $rid differ:"; sed 's/^/  | /' <<<"$got"
fi
if [[ -n $rid ]] && python3 - "$T/action_log.jsonl" "$rid" <<'EOF'
import json, sys
path, rid = sys.argv[1:]
recs = [json.loads(l) for l in open(path) if l.strip()]
got = [(r["pipeline"], r["step"], r["state"]) for r in recs if r["request_id"] == rid]
assert got == [("slow", "s1", "TIMEOUT"), ("slow", "s2", "SKIPPED")], got
EOF
then
  pass "timeout: JSON Lines file has s1 TIMEOUT, s2 SKIPPED"
else
  fail "timeout: JSON Lines file records for $rid differ"
fi
if grep -q "^$rid s2" "$T/commands" 2>/dev/null; then
  fail "timeout: s2 was commanded after s1 timed out"
fi

# shutdown removes the ready file
kill -INT "$node_pid"
wait "$node_pid" 2>/dev/null
if [[ ! -e $READY ]]; then
  pass "SIGINT: node exits and removes its ready file"
else
  fail "ready file still there after SIGINT"
fi

finish
