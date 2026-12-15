#!/usr/bin/env bash
set -uo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.." || exit 1

FIX=test/fixtures/scheduler_node
NS=/vision
fails=0
fail() { echo "FAIL: $*"; fails=$((fails + 1)); }
pass() { echo "ok:   $*"; }
finish() {
  if ((fails > 0)); then
    echo "runtime_image: $fails check(s) failed"
    exit 1
  fi
  echo "runtime_image: all checks passed"
  exit 0
}

mkdir -p .ros_ws
work=$(mktemp -d "$PWD/.ros_ws/runtime_image.XXXXXX")
containers=()
cleanup() {
  for c in "${containers[@]}"; do docker rm -f "$c" >/dev/null 2>&1; done
  rm -rf "$work"
}
trap cleanup EXIT

if grep -q 'docker run' README.md && grep -q 'pipeline_scheduler:runtime' README.md \
   && grep -q 'config/pipeline_scheduler.param.yaml' README.md; then
  pass "README shows how to start the scheduler from the runtime image and where the example config is"
else
  fail "README lacks a docker run example for the runtime image (pipeline_scheduler:runtime) and the example config path config/pipeline_scheduler.param.yaml"
fi

stage=$(awk '/^FROM / { active = ($NF == "runtime-test") } active' Dockerfile)
for suite in ros_env node_ldd; do
  if [[ -s test/bats/smoke/runtime-test/$suite.bats ]] \
     && grep -Eq '^COPY +test/bats/smoke/runtime-test/? +/smoke_test/? *$' <<<"$stage" \
     && grep -Eq '^RUN .*bats +/smoke_test/? *$' <<<"$stage"; then
    pass "runtime-test runs $suite.bats"
  else
    fail "runtime-test must copy and run $suite.bats"
  fi
done
if ! grep -Eq '^COPY +--from=builder +/ros-env-packages +/smoke_test/' <<<"$stage"; then
  fail "runtime-test must include the builder's ros-env-packages list"
fi

img=$(./script/local/image.sh runtime)
ci=$(env -u IMAGE_TAG_SUFFIX GITHUB_ACTIONS=true ./script/local/image.sh runtime)
if [[ -z ${GITHUB_ACTIONS:-} && $img == "$ci" ]]; then
  fail "local runtime image tag ${img##*:} is not separated per branch"
fi

if QUIET=1 ./script/local/build.sh runtime; then
  pass "build runtime stage"
else
  fail "build runtime stage"
  finish
fi
if docker image inspect "$img" >/dev/null 2>&1; then
  pass "runtime image tagged ${img##*:}"
else
  fail "runtime image tag ${img##*:} missing after build"
  finish
fi

if QUIET=1 ./script/local/build.sh runtime-test; then
  pass "build runtime-test stage (docker build --target runtime-test)"
else
  fail "build runtime-test stage"
fi

inside() { docker run --rm --network none --entrypoint bash "$img" -c "$1" 2>&1; }

if out=$(inside 'find / -xdev -type f -name pipeline_scheduler -perm /111 2>/dev/null; true'); grep -q '^/.*/pipeline_scheduler$' <<<"$out"; then
  pass "scheduler executable in image: $(head -1 <<<"$out")"
else
  fail "no executable pipeline_scheduler in runtime image"
fi

out=$(inside 'find / -xdev -path "*/share/pipeline_scheduler_msgs/package.xml" 2>/dev/null; find / -xdev -name "libpipeline_scheduler_msgs*.so" 2>/dev/null; true')
if grep -q 'package.xml' <<<"$out" && grep -q '\.so' <<<"$out"; then
  pass "pipeline_scheduler_msgs install (package.xml and libraries) in image"
else
  fail "pipeline_scheduler_msgs install missing in runtime image"
  sed 's/^/  | /' <<<"$out" | tail -5
fi

tools=$(inside 'for t in cargo rustc rustup colcon gcc cc; do command -v "$t" >/dev/null && echo "$t"; done; [[ -d /opt/rust ]] && echo /opt/rust; true')
if [[ -z $tools ]]; then
  pass "no build tools (cargo, rustc, rustup, colcon, gcc, cc, /opt/rust) in image"
else
  fail "build tools in runtime image: $(tr '\n' ' ' <<<"$tools")"
fi

src=$(inside 'find / -xdev \( -name "*.rs" -o -name Cargo.toml -o -name Cargo.lock \) -not -path "*/share/*/rust/*" 2>/dev/null | head -5; true')
if [[ -z $src ]]; then
  pass "no Rust sources or Cargo manifests in image (besides generated message bindings under share/*/rust)"
else
  fail "source files in runtime image:"; sed 's/^/  | /' <<<"$src"
fi

timeout --kill-after=5 30 docker run --rm --network none "$img" pipeline_scheduler \
  --ros-args -r __ns:=$NS >/dev/null 2>"$work/no_config.err"
status=$?
if ((status != 0 && status != 124 && status != 125 && status != 126 && status != 127)); then
  pass "no config: exit $status"
else
  fail "no config: want the scheduler to exit non-zero (got $status)"
  sed 's/^/  | /' "$work/no_config.err" | tail -5
fi

cat >"$work/params.yaml" <<EOF
/**:
  ros__parameters:
    pipelines:
      configs: ["/fixtures/chain.toml"]
    action_log:
      path: /tmp/action_log.jsonl
    scheduler:
      tick_ms: 50
EOF
chmod a+r "$work/params.yaml"

name=ps-runtime-$$
containers+=("$name")
if ! docker run -d --name "$name" --network none -e ROS_NODE_READY_DIR=/tmp/ready \
     -v "$PWD/$FIX:/fixtures:ro" -v "$work/params.yaml:/params.yaml:ro" \
     "$img" pipeline_scheduler --ros-args -r __ns:=$NS --params-file /params.yaml >/dev/null; then
  fail "with config: docker run failed"
  finish
fi
ready=0
for _ in $(seq 1 150); do
  if docker exec "$name" test -f /tmp/ready/vision.pipeline_scheduler 2>/dev/null; then
    ready=1
    break
  fi
  [[ $(docker inspect -f '{{.State.Running}}' "$name" 2>/dev/null) == true ]] || break
  sleep 0.2
done
if ((ready)); then
  pass "with config: scheduler starts and writes its ready file"
else
  fail "with config: scheduler not ready within 30 s"
  docker logs "$name" 2>&1 | sed 's/^/  | /' | tail -10
fi

finish
