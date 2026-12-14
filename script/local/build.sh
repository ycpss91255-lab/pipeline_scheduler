#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."

stage=$1
service_name=$stage
target_override=
if [[ $stage == runtime-test ]]; then
  service_name=runtime
  target_override=runtime-test
elif [[ -n ${GITHUB_ACTIONS:-} ]]; then
  exec ./script/build.sh "$stage"
fi

./script/build.sh test-tools-stage
tools=${TEST_TOOLS_IMAGE:-test-tools:$(tr -d '[:space:]' < .base/.version)}

service="$(docker compose -f compose.yaml --env-file .env.generated config --format json "$service_name" |
  jq -c --arg s "$service_name" --arg t "$target_override" '.services[$s].build | if $t != "" then .target = $t else . end')"
args=()
while IFS= read -r arg; do
  args+=(--build-arg "$arg")
done < <(jq -r '.args // {} | to_entries[] | "\(.key)=\(.value)"' <<<"$service")

exec docker build --target "$(jq -r .target <<<"$service")" "${args[@]}" \
  --build-arg "TEST_TOOLS_IMAGE=$tools" -t "$(./script/local/image.sh "$stage")" \
  -f "$(jq -r .dockerfile <<<"$service")" "$(jq -r .context <<<"$service")"
