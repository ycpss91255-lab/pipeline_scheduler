#!/usr/bin/env bash
set -euo pipefail

name="ps-test-ipc-$$"
if ! trace=$(bash -x script/local/run.sh test --detach --name "$name" -- sleep 60 2>&1); then
  echo "FAIL: run.sh could not start the IPC test container"
  echo "$trace"
  exit 1
fi
trap 'docker rm -f "$name" >/dev/null' EXIT

mode=$(docker inspect --format '{{.HostConfig.IpcMode}}' "$name")
echo "test container HostConfig.IpcMode=$mode"
if [[ $mode != private ]]; then
  echo "FAIL: expected HostConfig.IpcMode=private, got $mode"
  exit 1
fi
if ! grep -Eq '^\+ exec docker run .*--ipc(=| )private ' <<<"$trace"; then
  echo "FAIL: run.sh did not explicitly pass --ipc private to docker run"
  exit 1
fi
echo "ok:   run.sh explicitly sets private IPC"
