#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."

image="$(./script/local/image.sh "$1")"
shift
opts=()
while (($# > 0)) && [[ $1 != -- ]]; do
  opts+=("$1")
  shift
done
shift

exec docker run --rm --ipc private -u "$(id -u):$(id -g)" -v "$PWD:/work" -w /work \
  -e HOME=/tmp "${opts[@]}" "$image" "$@"
