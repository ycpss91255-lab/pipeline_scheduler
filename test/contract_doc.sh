#!/usr/bin/env bash
# doc/contract.md covers the four contract items of issue #2 (接點 1–4) and
# stays in sync with pipeline_scheduler_msgs (field names are read from the
# .msg/.srv files, not hard-coded). Runs inside Docker (see `just test-doc`),
# cwd = repo root. Example correctness is checked in contract/tests/doc_examples.rs.
set -uo pipefail
export LC_ALL=C.UTF-8

DOC=doc/contract.md
MSGS=pipeline_scheduler_msgs
fails=0
fail() { echo "FAIL: $*"; fails=$((fails + 1)); }
pass() { echo "ok:   $*"; }

if [[ ! -f $DOC ]]; then
  echo "FAIL: $DOC not found"
  exit 1
fi

# Markdown heading lines outside fenced code blocks (a "# ..." comment inside
# a ```text block is not a heading).
headings() {
  awk '/^[ \t]*(```|~~~)/ { fence = !fence; next } !fence && /^#+ / { print }' "$DOC"
}

# Section under the first heading matching ERE $1, up to the next heading
# (outside code fences).
section_text() {
  awk -v re="$1" '
    /^[ \t]*(```|~~~)/ { fence = !fence; if (on) print; next }
    !fence && /^#+ / { if (on) exit; if ($0 ~ re) on = 1 }
    on { print }' "$DOC"
}

# A whole word made of [A-Za-z0-9_] (Chinese text next to it does not join it).
word_re() { printf '(^|[^A-Za-z0-9_])%s([^A-Za-z0-9_]|$)' "$1"; }

# --- 1. one section per contract item --------------------------------------
check_heading() {  # <label> <ERE>
  if headings | grep -qE "$2"; then pass "section: $1"; else fail "no heading for $1 (/$2/)"; fi
}
check_heading "訊息 package pipeline_scheduler_msgs" 'pipeline_scheduler_msgs'
check_heading "module.toml" 'module\.toml'
check_heading "config.toml 接線格式" 'config\.toml'
check_heading "接線公告在參數分層中的位置" '參數分層'
check_heading "規格缺口／待確認" '規格缺口|待確認'

# --- 2. every type and every field/constant name of the msgs package -------
ifaces=(msg/StepStatus.msg msg/StepCommand.msg msg/Wiring.msg msg/WiringEntry.msg srv/Run.srv)
for f in "${ifaces[@]}"; do
  path=$MSGS/$f
  type=$(basename "$f"); type=${type%.*}
  if grep -qE "$(word_re "$type")" "$DOC"; then pass "type $type mentioned"; else fail "type $type not mentioned in $DOC"; fi
  if [[ ! -f $path ]]; then
    fail "$path not found (field names are read from it)"; continue
  fi
  names=$(sed 's/#.*//' "$path" | awk '
    /^[ \t]*$/ || /^---/ { next }
    /=/ { split($0, a, "="); n = split(a[1], w, /[ \t]+/); print w[n]; next }
    { print $2 }')
  if [[ -z $names ]]; then fail "$path: no fields parsed"; continue; fi
  for n in $names; do
    if grep -qE "$(word_re "$n")" "$DOC"; then
      pass "$type.$n documented"
    else
      fail "$type.$n (from $path) not mentioned in $DOC"
    fi
  done
done

# --- 3. Run and StepCommand are marked 暫定 (pending S3) ---------------------
for t in Run StepCommand; do
  re=$(word_re "$t")
  found=0
  while IFS= read -r h; do
    # section_text takes the first heading matching; anchor on this exact heading.
    esc=$(printf '%s' "$h" | sed 's/[][\.*^$+?(){}|/]/\\&/g')
    if section_text "^${esc}\$" | grep -q '暫定'; then found=1; break; fi
  done < <(headings | grep -E "$re")
  if (( found )); then pass "$t section marked 暫定"; else fail "no section about $t is marked 暫定"; fi
done

if (( fails > 0 )); then
  echo "contract_doc: $fails check(s) failed"
  exit 1
fi
echo "contract_doc: all checks passed"
