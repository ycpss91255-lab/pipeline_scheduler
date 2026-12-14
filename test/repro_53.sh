#!/usr/bin/env bash
set -uo pipefail

WS=$PWD/.ros_ws
PKG=pipeline_scheduler_msgs
rounds=${1:-5}
host=${HOSTNAME:-unknown}
mkdir -p "$WS"

set +u
# shellcheck disable=SC1091
source /opt/ros/humble/setup.bash
set -u

if [[ ${REPRO_PREPARE:-0} == 1 ]]; then
  colcon --log-base "$WS/log" build --base-paths "$PKG" --packages-select "$PKG" \
    --build-base "$WS/build" --install-base "$WS/install" >/dev/null || exit 1
  set +u
  # shellcheck disable=SC1091
  source "$WS/install/setup.bash"
  set -u
  cargo build --quiet --manifest-path ros/Cargo.toml --target-dir "$WS/target" --bin pipeline_scheduler || exit 1
  cargo build --quiet --manifest-path test/fixtures/sched_e2e/Cargo.toml --target-dir "$WS/target" || exit 1
  echo "repro_53: prepared"
  exit 0
fi

set +u
# shellcheck disable=SC1091
source "$WS/install/setup.bash"
set -u

headers() {
  grep -ho "run request: writer_guid=[0-9a-f]* sequence_number=[0-9]*" "$@" 2>/dev/null
}

failed_rounds=0 headers_seen=0 dup_headers=0 dup_commands=0
for ((i = 1; i <= rounds; i++)); do
  bash test/scheduler_node.sh >"$WS/repro_53.$host.$i.node.log" 2>&1
  node=$?
  cp "$WS/scheduler_node/commands" "$WS/repro_53.$host.$i.commands" 2>/dev/null
  cp "$WS/scheduler_node/node.err" "$WS/repro_53.$host.$i.node.err" 2>/dev/null
  bash test/scheduler_e2e.sh >"$WS/repro_53.$host.$i.e2e.log" 2>&1
  e2e=$?
  cp "$WS/sched_e2e/scheduler.log" "$WS/repro_53.$host.$i.e2e.err" 2>/dev/null
  logs=("$WS/repro_53.$host.$i.node.err" "$WS/repro_53.$host.$i.e2e.err")
  n=$(headers "${logs[@]}" | wc -l)
  d=$(headers "${logs[@]}" | sort | uniq -d | wc -l)
  c=$(sort "$WS/repro_53.$host.$i.commands" 2>/dev/null | uniq -d | wc -l)
  ((node != 0 || e2e != 0)) && failed_rounds=$((failed_rounds + 1))
  headers_seen=$((headers_seen + n)) dup_headers=$((dup_headers + d)) dup_commands=$((dup_commands + c))
  echo "round $i: host=$host scheduler_node=$node scheduler_e2e=$e2e headers_seen=$n dup_headers=$d dup_commands=$c"
  ((node != 0 || e2e != 0)) && grep -h "^FAIL" "$WS/repro_53.$host.$i.node.log" "$WS/repro_53.$host.$i.e2e.log" | sed 's/^/  | /'
done
echo "repro_53: host=$host rounds=$rounds failed_rounds=$failed_rounds headers_seen=$headers_seen dup_headers=$dup_headers dup_commands=$dup_commands"
((failed_rounds == 0))
