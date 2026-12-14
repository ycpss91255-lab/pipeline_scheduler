#!/usr/bin/env bash
set -uo pipefail

SENTINEL_SRC=${IMAGE_TAG_SENTINEL:-ghcr.io/ycpss91255-lab/ros_node-rs:main-rust-base}
A=ps-iso-a-$$
B=ps-iso-b-$$

img_a=$(env -u GITHUB_ACTIONS IMAGE_TAG_SUFFIX="$A" ./script/local/image.sh test)
img_b=$(env -u GITHUB_ACTIONS IMAGE_TAG_SUFFIX="$B" ./script/local/image.sh test)
plain=$(env -u IMAGE_TAG_SUFFIX GITHUB_ACTIONS=true ./script/local/image.sh test)
echo "worktree A tag: ${img_a##*:}"
echo "worktree B tag: ${img_b##*:}"

if [[ $img_a == "$img_b" || $img_a == "$plain" || $img_b == "$plain" ]]; then
  echo "FAIL: image.sh gives a shared tag for both worktrees (A ${img_a##*:}, B ${img_b##*:}, CI ${plain##*:}); not touching docker"
  exit 1
fi

cleanup() { docker image rm "$img_a" "$img_b" >/dev/null 2>&1; }
trap cleanup EXIT

if ! docker image tag "$SENTINEL_SRC" "$img_a"; then
  echo "FAIL: cannot tag sentinel image $SENTINEL_SRC as ${img_a##*:}"
  exit 1
fi
want=$(docker image inspect -f '{{.Id}}' "$img_a")

if ! IMAGE_TAG_SUFFIX="$B" just _image-test; then
  echo "FAIL: building the test image for worktree B failed"
  exit 1
fi

fails=0
if docker image inspect "$img_b" >/dev/null 2>&1; then
  echo "ok:   worktree B build produced tag ${img_b##*:}"
else
  echo "FAIL: worktree B build did not produce tag ${img_b##*:}"
  fails=$((fails + 1))
fi

got=$(docker image inspect -f '{{.Id}}' "$img_a" 2>/dev/null || echo missing)
if [[ $got == "$want" ]]; then
  echo "ok:   worktree A tag ${img_a##*:} untouched by worktree B build"
else
  echo "FAIL: worktree A tag ${img_a##*:} changed ($want -> $got) by worktree B build"
  fails=$((fails + 1))
fi

if IMAGE_TAG_SUFFIX="$B" ./script/local/run.sh test -- true >/dev/null 2>&1; then
  echo "ok:   run.sh runs worktree B image"
else
  echo "FAIL: run.sh cannot run worktree B image"
  fails=$((fails + 1))
fi

exit $((fails > 0))
