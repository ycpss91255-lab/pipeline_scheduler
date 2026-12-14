#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."

env_value() {
  sed -n "s/^$1=//p" .env.generated | tail -n 1
}

tag=$1
if [[ -z ${GITHUB_ACTIONS:-} ]]; then
  suffix=${IMAGE_TAG_SUFFIX:-$(git symbolic-ref --short -q HEAD || git rev-parse --short HEAD)}
  tag="$tag-$(printf '%s' "$suffix" | tr -c 'A-Za-z0-9_.-' '-')"
  tag=${tag:0:128}
fi

user="$(env_value DOCKER_HUB_USER)"
echo "${user:-local}/$(env_value IMAGE_NAME):$tag"
