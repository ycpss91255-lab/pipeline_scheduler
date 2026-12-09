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
check_heading "已定案紀錄（原規格缺口表）" '已定案'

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

# --- 3. #2 decisions (2026-12-08) are in: every format is decided, so no
# 暫定 / 草案 marker (of any kind) is left ------------------------------------
if grep -qE '暫定|草案|待 ?S3' "$DOC"; then
  fail "$DOC still has 暫定/草案 markers: $(grep -nE '暫定|草案|待 ?S3' "$DOC" | head -5 | tr '\n' ';')"
else
  pass "no 暫定 / 草案 markers"
fi

# Fixed strings the decided contract must document.
for needle in '[request_params]' '[[input]]' '[modules]' 'timeout_ms' \
              'scheduler.step' 'scheduler.wiring.enabled'; do
  if grep -qF -- "$needle" "$DOC"; then pass "documents $needle"; else fail "$DOC does not mention $needle"; fi
done
# Run.params / StepCommand.params as a word.
if grep -qE "$(word_re params)" "$DOC"; then pass "documents params"; else fail "$DOC does not mention params"; fi

# The decided section must not still be a list of open questions.
if section_text '已定案' | grep -qE '待確認|待定|TBD'; then
  fail "已定案 section still has open items (待確認/待定/TBD)"
else
  pass "已定案 section has no open items"
fi

# DONE with a detail (decision 2026-12-08): a module that skips some items
# still reports DONE and lists them in detail; 5.1 shows done_with and the
# detail row of 1.3 covers DONE (not only FAILED / TIMEOUT / SKIPPED).
if grep -qE "$(word_re done_with)" "$DOC"; then
  pass "documents StepRequest::done_with"
else
  fail "$DOC does not mention done_with (DONE with a detail)"
fi
detail_row=$(section_text '1\.3' | grep -E '^\| *`detail`')
if [[ -n $detail_row ]] && grep -qF 'DONE' <<<"$detail_row"; then
  pass "1.3 detail row covers DONE"
else
  fail "1.3 detail row does not cover DONE (e.g. the skipped items): ${detail_row:-<no detail row>}"
fi

# StepNode accessors (decision on #2, v0.1.2): chapter 5 names the four
# read-only accessors a node uses instead of declaring scheduler.* itself.
ch5=$(section_text '^## 5\.'; section_text '^### 5\.1'; section_text '^### 5\.2'; section_text '^### 5\.3')
for acc in step scheduler_node wiring_enabled input_buffer; do
  if grep -qE "(^|[^A-Za-z0-9_])${acc}\\(\\)" <<<"$ch5"; then
    pass "chapter 5 documents StepNode::$acc()"
  else
    fail "chapter 5 does not mention the accessor $acc()"
  fi
done

if (( fails > 0 )); then
  echo "contract_doc: $fails check(s) failed"
  exit 1
fi
echo "contract_doc: all checks passed"
