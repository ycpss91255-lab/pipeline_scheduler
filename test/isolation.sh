#!/usr/bin/env bash
set -uo pipefail

IMAGE=${ROS_RUST_IMAGE:-ghcr.io/ycpss91255-lab/ros_node-rs:main-rust-base}
NAME=ps-isolation-interferer-$$

cleanup() { docker rm -f "$NAME" >/dev/null 2>&1; }
trap cleanup EXIT

if ! docker run -d --rm --name "$NAME" -u "$(id -u):$(id -g)" \
     -v "$PWD:/work:ro" -w /work -e HOME=/tmp -e ROS_LOG_DIR=/tmp/ros_log \
     "$IMAGE" bash -c 'source /opt/ros/humble/setup.bash && exec python3 test/fixtures/interferer/interferer.py' \
     >/dev/null; then
  echo "FAIL: interferer container did not start"
  exit 1
fi

end=$((SECONDS + 30))
until docker logs "$NAME" 2>&1 | grep -q "interferer: publishing"; do
  if ((SECONDS >= end)); then
    echo "FAIL: interferer did not come up"; docker logs "$NAME" 2>&1 | tail -20
    exit 1
  fi
  sleep 0.5
done
echo "interferer $NAME up on the default Docker network"

if just test-ros "$@"; then
  echo "isolation: test-ros passed while another ROS container was publishing"
  exit 0
fi
echo "isolation: test-ros failed while another ROS container was publishing"
exit 1
