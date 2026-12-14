#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."

env_value() {
  sed -n "s/^$1=//p" .env.generated | tail -n 1
}

user="$(env_value DOCKER_HUB_USER)"
echo "${user:-local}/$(env_value IMAGE_NAME):$1"
