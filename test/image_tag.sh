#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C.UTF-8

SRC="$PWD/script/local/image.sh"
fails=0
fail() { echo "FAIL: $*"; fails=$((fails + 1)); }
pass() { echo "ok:   $*"; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

make_repo() {
  local dir="$work/$1" branch=$2
  mkdir -p "$dir/script/local"
  cp "$SRC" "$dir/script/local/image.sh"
  printf 'DOCKER_HUB_USER=someone\nIMAGE_NAME=pipeline_scheduler\n' > "$dir/.env.generated"
  git -C "$dir" init -q -b "$branch"
  git -C "$dir" -c user.name=t -c user.email=t@example.invalid commit -q --allow-empty -m init
  echo "$dir"
}

image_of() {
  local dir=$1
  shift
  env -u GITHUB_ACTIONS -u IMAGE_TAG_SUFFIX "$@" bash "$dir/script/local/image.sh" "${STAGE:-devel}" 2>&1
}

expect() {
  local what=$1 want=$2 got=$3
  if [[ $got == "$want" ]]; then pass "$what: $got"; else fail "$what: got '$got', want '$want'"; fi
}

a=$(make_repo a fix/48-image-tag-per-branch)
b=$(make_repo b feat/other_work)
c=$(make_repo c 'weird/Br@nch:name')

expect "branch fix/48-image-tag-per-branch, devel" \
  "someone/pipeline_scheduler:devel-fix-48-image-tag-per-branch" "$(image_of "$a")"
expect "branch fix/48-image-tag-per-branch, test" \
  "someone/pipeline_scheduler:test-fix-48-image-tag-per-branch" "$(STAGE=test image_of "$a")"
expect "branch feat/other_work, devel" \
  "someone/pipeline_scheduler:devel-feat-other_work" "$(image_of "$b")"
expect "branch with characters invalid in a docker tag" \
  "someone/pipeline_scheduler:devel-weird-Br-nch-name" "$(image_of "$c")"

if [[ $(image_of "$a") != "$(image_of "$b")" ]]; then
  pass "different branches give different images"
else
  fail "different branches give the same image $(image_of "$a")"
fi

expect "IMAGE_TAG_SUFFIX overrides the branch part" \
  "someone/pipeline_scheduler:devel-mine" "$(image_of "$a" IMAGE_TAG_SUFFIX=mine)"
expect "IMAGE_TAG_SUFFIX is the same on every branch" \
  "$(image_of "$a" IMAGE_TAG_SUFFIX=mine)" "$(image_of "$b" IMAGE_TAG_SUFFIX=mine)"

expect "GITHUB_ACTIONS keeps the plain stage tag (devel)" \
  "someone/pipeline_scheduler:devel" "$(image_of "$a" GITHUB_ACTIONS=true)"
expect "GITHUB_ACTIONS keeps the plain stage tag (test)" \
  "someone/pipeline_scheduler:test" "$(STAGE=test image_of "$b" GITHUB_ACTIONS=true)"

long=$(make_repo d "feat/$(printf 'x%.0s' {1..200})")
tag=$(image_of "$long")
tag=${tag##*:}
if ((${#tag} <= 128)) && [[ $tag =~ ^[A-Za-z0-9_][A-Za-z0-9_.-]*$ ]]; then
  pass "long branch name gives a valid docker tag (${#tag} chars)"
else
  fail "long branch name gives an invalid docker tag '$tag' (${#tag} chars)"
fi

if ((fails > 0)); then
  echo "image_tag: $fails failure(s)"
  exit 1
fi
echo "image_tag: all passed"
