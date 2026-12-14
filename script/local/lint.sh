#!/usr/bin/env bash
set -uo pipefail

PKG=pipeline_scheduler_msgs
WS=$PWD/.ros_ws
mkdir -p "$WS"

missing=()
command -v cargo >/dev/null 2>&1 || missing+=(cargo)
command -v colcon >/dev/null 2>&1 || missing+=(colcon)
[[ -f /opt/ros/humble/setup.bash ]] || missing+=(ros-humble)
cargo fmt --version >/dev/null 2>&1 || missing+=(rustfmt)
cargo clippy --version >/dev/null 2>&1 || missing+=(clippy)
if ((${#missing[@]})); then
  echo "FAIL: missing in image: ${missing[*]} (use ghcr.io/ycpss91255-lab/ros_node-rs:main-rust-base)"
  exit 1
fi

set +u
# shellcheck disable=SC1091
source /opt/ros/humble/setup.bash
set -u
if ! colcon --log-base "$WS/log" build --base-paths "$PKG" --packages-select "$PKG" \
     --build-base "$WS/build" --install-base "$WS/install" >/dev/null; then
  echo "FAIL: colcon build of $PKG failed"
  exit 1
fi
set +u
# shellcheck disable=SC1091
source "$WS/install/setup.bash"
set -u

mapfile -t workspaces < <(find . \( -path ./target -o -path ./.cargo-home -o -path ./.ros_ws -o -path ./.git \
  -o -name build -o -name install -o -name log \) -prune -o -name Cargo.toml -print | sort | xargs -r grep -l '^\[workspace\]')
if ((${#workspaces[@]} == 0)); then
  echo "FAIL: no Cargo workspace found"
  exit 1
fi

rc=0
for manifest in "${workspaces[@]}"; do
  dir=$(dirname "$manifest")
  locked=--locked
  case $dir in ./test/fixtures/*) locked= ;; esac
  echo "cargo fmt --all --check: $dir"
  (cd "$dir" && cargo fmt --all --check) || rc=1
  echo "cargo clippy --workspace --all-targets $locked -- -D warnings: $dir"
  (cd "$dir" && cargo clippy --workspace --all-targets $locked --target-dir "$WS/target" -- -D warnings) || rc=1
done
exit $rc
