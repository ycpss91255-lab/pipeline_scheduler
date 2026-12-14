#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C.UTF-8

BASE_TAG=v0.43.0-rc9
IMAGE_NAME=pipeline_scheduler
fails=0
fail() { echo "FAIL: $*"; fails=$((fails + 1)); }
pass() { echo "ok:   $*"; }

if [[ -f .base/.version ]]; then
  ver=$(tr -d '[:space:]' < .base/.version)
  if [[ $ver == "$BASE_TAG" ]]; then pass ".base/.version is $BASE_TAG"; else fail ".base/.version is '$ver', want $BASE_TAG"; fi
else
  fail ".base/.version not found"
fi

if ! git rev-parse --git-dir >/dev/null 2>&1; then
  fail "git repository not readable; cannot verify .base subtree"
else
  squash=$(git log --format=%H -1 --grep='^git-subtree-dir: \.base/\?$' --grep="^Squashed '\.base/' content" --all-match HEAD 2>/dev/null)
  if [[ -z $squash ]]; then
    fail "no squashed subtree commit for .base (git-subtree-dir: .base) in HEAD history"
  else
    pass ".base subtree squash commit ${squash:0:12}"
    want=$(git rev-parse "$squash^{tree}")
    have=$(git rev-parse HEAD:.base 2>/dev/null || echo none)
    if [[ $have == "$want" ]]; then pass ".base tree at HEAD matches the subtree squash commit"; else fail ".base tree at HEAD ($have) differs from subtree squash commit tree ($want): hand-modified"; fi
  fi
  dirty=$(git status --porcelain -- .base 2>/dev/null)
  if [[ -z $dirty ]]; then pass ".base has no uncommitted changes"; else fail ".base has uncommitted changes"; fi
fi

check_link() {
  local link=$1 target=$2
  if [[ -L $link && $(readlink "$link") == "$target" ]]; then
    pass "$link -> $target"
  else
    fail "$link is not a symlink to $target (got: $(readlink "$link" 2>/dev/null || echo "not a symlink"))"
  fi
}
check_link justfile script/justfile
check_link script/justfile ../.base/dist/script/justfile

LOCAL=script/local/justfile.local
if [[ -f $LOCAL ]]; then
  for r in test lint test-comments test-rust test-msgs test-doc test-ci test-ros test-isolation; do
    if grep -qE "^${r}( [^:]*)?:" "$LOCAL"; then pass "$LOCAL defines recipe $r"; else fail "$LOCAL does not define recipe $r"; fi
  done
else
  fail "$LOCAL not found"
fi

if grep -rnI 'rust:1-bookworm' justfile script/local 2>/dev/null; then
  fail "just recipes still run rust:1-bookworm directly"
else
  pass "no recipe runs rust:1-bookworm directly"
fi

if [[ -f Dockerfile ]]; then
  chain=$(grep -E '^[[:space:]]*FROM[[:space:]]' Dockerfile | awk '{ for (i = 1; i <= NF; i++) if (toupper($i) == "AS") print $(i - 1) ">" $(i + 1) }')
  for edge in sys\>rust-base rust-base\>devel-base devel-base\>devel devel\>devel-test; do
    if grep -qxF "$edge" <<<"$chain"; then pass "Dockerfile stage ${edge/>/ -> }"; else fail "Dockerfile has no stage ${edge/>/ -> }"; fi
  done
  if grep -qE '^\$\{?BASE_IMAGE\}?>sys$' <<<"$chain"; then pass "Dockerfile sys stage FROM BASE_IMAGE"; else fail "Dockerfile sys stage is not FROM \${BASE_IMAGE}"; fi
else
  fail "Dockerfile not found"
fi

if [[ -f setup.toml ]]; then
  first_rule=$(awk '/^\[\[image\.rules\]\]/ { on = 1; next } on && /^rule[[:space:]]*=/ { print; exit }' setup.toml)
  if [[ $first_rule =~ ^rule[[:space:]]*=[[:space:]]*\"string:${IMAGE_NAME}\"$ ]]; then
    pass "setup.toml first image rule is string:$IMAGE_NAME"
  else
    fail "setup.toml first image rule is not string:$IMAGE_NAME (got: ${first_rule:-none})"
  fi
else
  fail "setup.toml not found"
fi

if [[ -f compose.yaml ]]; then
  out=$(python3 - "$IMAGE_NAME" <<'PY'
import sys, yaml
name = sys.argv[1]
try:
    doc = yaml.safe_load(open("compose.yaml", encoding="utf-8")) or {}
except yaml.YAMLError as e:
    print(f"FAIL: compose.yaml: invalid YAML: {e}")
    sys.exit(0)
svcs = doc.get("services") or {}
for svc, target in (("devel", "devel"), ("test", "devel-test")):
    s = svcs.get(svc)
    if not isinstance(s, dict):
        print(f"FAIL: compose.yaml has no service {svc}")
        continue
    t = (s.get("build") or {}).get("target")
    print(("ok:   " if t == target else "FAIL: ") + f"compose.yaml service {svc} build target {t!r} (want {target!r})")
    img = str(s.get("image", ""))
    print(("ok:   " if f"/{name}:" in img else "FAIL: ") + f"compose.yaml service {svc} image {img!r} (want */{name}:*)")
PY
)
  echo "$out"
  fails=$((fails + $(grep -c '^FAIL:' <<<"$out")))
else
  fail "compose.yaml not found"
fi

if ((fails)); then
  echo "base_structure: $fails check(s) failed"
  exit 1
fi
echo "base_structure: all checks passed"
