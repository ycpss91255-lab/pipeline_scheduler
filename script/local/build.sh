#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."

stage=$1
if [[ -n ${GITHUB_ACTIONS:-} ]]; then
  exec ./script/build.sh "$stage"
fi

./script/build.sh test-tools-stage
tools=${TEST_TOOLS_IMAGE:-test-tools:$(tr -d '[:space:]' < .base/.version)}

service="$(docker compose -f compose.yaml --env-file .env.generated config --format json "$stage" |
  jq -c --arg s "$stage" '.services[$s].build')"
args=()
while IFS= read -r arg; do
  args+=(--build-arg "$arg")
done < <(jq -r '.args // {} | to_entries[] | "\(.key)=\(.value)"' <<<"$service")

exec docker build --target "$(jq -r .target <<<"$service")" "${args[@]}" \
  --build-arg "TEST_TOOLS_IMAGE=$tools" -t "$(./script/local/image.sh "$stage")" \
  -f "$(jq -r .dockerfile <<<"$service")" "$(jq -r .context <<<"$service")"
