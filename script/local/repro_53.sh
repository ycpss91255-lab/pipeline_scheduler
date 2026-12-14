#!/usr/bin/env bash
set -uo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."

rounds=${1:-5}
cpus=${2:-1}
parallel=${3:-1}

in_docker() {
  local net=$1; shift
  ./script/local/run.sh test --network "$net" --cpus "$cpus" -e ROS_LOG_DIR=/tmp/ros_log -e SCHED_LOG_LEVEL=debug \
    -e CARGO_HOME=/work/.ros_ws/cargo-home "$@"
}

nets=()
cleanup() { for n in "${nets[@]}"; do docker network rm "$n" >/dev/null 2>&1; done; }
trap cleanup EXIT
trap 'exit 130' INT TERM

for ((k = 0; k <= parallel; k++)); do
  nets+=("ps-repro-53-$$-$k")
  docker network create "${nets[k]}" >/dev/null || exit 1
done

echo "repro_53: rounds=$rounds cpus=$cpus parallel=$parallel (containers sharing this checkout)"
in_docker "${nets[0]}" -e REPRO_PREPARE=1 -- bash test/repro_53.sh || exit 1

pids=()
for ((k = 1; k <= parallel; k++)); do
  in_docker "${nets[k]}" -- bash test/repro_53.sh "$rounds" &
  pids+=("$!")
  sleep 0.2
done
status=0
for p in "${pids[@]}"; do wait "$p" || status=1; done
exit "$status"
