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
names=()
pids=()
cleanup() {
  ((${#pids[@]})) && kill "${pids[@]}" 2>/dev/null
  ((${#names[@]})) && docker rm -f "${names[@]}" >/dev/null 2>&1
  for p in "${pids[@]}"; do wait "$p" 2>/dev/null; done
  ((${#names[@]})) && docker rm -f "${names[@]}" >/dev/null 2>&1
  for n in "${nets[@]}"; do docker network rm "$n" >/dev/null 2>&1; done
}
trap cleanup EXIT
trap 'exit 130' INT TERM

for ((k = 0; k <= parallel; k++)); do
  nets+=("ps-repro-53-$$-$k")
  docker network create "${nets[k]}" >/dev/null || exit 1
done

echo "repro_53: rounds=$rounds cpus=$cpus parallel=$parallel (containers sharing this checkout)"
names+=("${nets[0]}")
in_docker "${nets[0]}" --name "${nets[0]}" -e REPRO_PREPARE=1 -- bash test/repro_53.sh &
pids+=("$!")
wait "${pids[0]}" || exit 1
pids=()

for ((k = 1; k <= parallel; k++)); do
  names+=("${nets[k]}")
  in_docker "${nets[k]}" --name "${nets[k]}" -- bash test/repro_53.sh "$rounds" &
  pids+=("$!")
  sleep 0.2
done
status=0
for p in "${pids[@]}"; do wait "$p" || status=1; done
exit "$status"
