#!/usr/bin/env bash
set -uo pipefail

PKG=pipeline_scheduler_msgs
WS=$PWD/.ros_ws
RUNS=${REPRO_RUNS:-20}
KEEP=$WS/repro_57
mkdir -p "$WS"
rm -rf "$KEEP"
mkdir -p "$KEEP"

set +u
# shellcheck disable=SC1091
source /opt/ros/humble/setup.bash
set -u
if ! colcon --log-base "$WS/log" build --base-paths "$PKG" --packages-select "$PKG" \
     --build-base "$WS/build" --install-base "$WS/install" >"$KEEP/colcon.log" 2>&1; then
  echo "repro_57: colcon build of $PKG failed"; tail -30 "$KEEP/colcon.log"
  exit 2
fi
set +u
# shellcheck disable=SC1091
source "$WS/install/setup.bash"
set -u

echo "repro_57: $RUNS run(s) of test/scheduler_realtime.sh, nproc $(nproc), cpu quota $(cat /sys/fs/cgroup/cpu.max 2>/dev/null || echo unknown)"
failed=0
for ((i = 1; i <= RUNS; i++)); do
  bash test/scheduler_realtime.sh >"$KEEP/run-$i.out" 2>&1
  status=$?
  startup=$(grep -h "startup at" "$WS/sched_realtime/scheduler.log" 2>/dev/null | sed 's/.*startup at/startup at/')
  if ((status == 0)); then
    echo "run $i: pass | ${startup:-no startup line}"
  else
    failed=$((failed + 1))
    cp -a "$WS/sched_realtime" "$KEEP/run-$i"
    echo "run $i: FAIL | ${startup:-no startup line}"
    grep -E '^(FAIL|  driver \| driver:)' "$KEEP/run-$i.out" | sed 's/^/    /'
  fi
done
echo "repro_57: $failed of $RUNS run(s) failed"
((failed == 0))
