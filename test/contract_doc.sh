#!/usr/bin/env bash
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

headings() {
  awk '/^[ \t]*(```|~~~)/ { fence = !fence; next } !fence && /^#+ / { print }' "$DOC"
}

section_text() {
  awk -v re="$1" '
    /^[ \t]*(```|~~~)/ { fence = !fence; if (on) print; next }
    !fence && /^#+ / { if (on) exit; if ($0 ~ re) on = 1 }
    on { print }' "$DOC"
}

word_re() { printf '(^|[^A-Za-z0-9_])%s([^A-Za-z0-9_]|$)' "$1"; }

check_heading() {
  if headings | grep -qE "$2"; then pass "section: $1"; else fail "no heading for $1 (/$2/)"; fi
}
check_heading "訊息 package pipeline_scheduler_msgs" 'pipeline_scheduler_msgs'
check_heading "module.toml" 'module\.toml'
check_heading "config.toml 接線格式" 'config\.toml'
check_heading "接線公告在參數分層中的位置" '參數分層'
check_heading "已定案紀錄（原規格缺口表）" '已定案'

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

if grep -qE '暫定|草案|待 ?S3' "$DOC"; then
  fail "$DOC still has 暫定/草案 markers: $(grep -nE '暫定|草案|待 ?S3' "$DOC" | head -5 | tr '\n' ';')"
else
  pass "no 暫定 / 草案 markers"
fi

for needle in '[request_params]' '[[input]]' '[modules]' 'timeout_ms' \
              'scheduler.step' 'scheduler.wiring.enabled'; do
  if grep -qF -- "$needle" "$DOC"; then pass "documents $needle"; else fail "$DOC does not mention $needle"; fi
done
if grep -qE "$(word_re params)" "$DOC"; then pass "documents params"; else fail "$DOC does not mention params"; fi

if section_text '已定案' | grep -qE '待確認|待定|TBD'; then
  fail "已定案 section still has open items (待確認/待定/TBD)"
else
  pass "已定案 section has no open items"
fi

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

skipped_row=$(section_text '^### 1\.2' | grep -E '^\| *`skipped_inputs` *\| *`string\[\]` *\|')
if [[ -n $skipped_row ]]; then
  pass "1.2 table has skipped_inputs (string[])"
else
  fail "1.2 StepCommand table has no \`skipped_inputs\` | \`string[]\` row"
fi

run_contract=$(section_text '^### 1\.1')
if grep -qE 'request_id.*生命週期.*重啟.*唯一' <<<"$run_contract"; then
  pass "Run request_id is unique throughout the scheduler lifetime and across restarts"
else
  fail "1.1 must guarantee request_id uniqueness throughout the scheduler lifetime and across restarts"
fi
if grep -qE 'step *不得假設.*格式' <<<"$run_contract"; then
  pass "steps must not assume a request_id format"
else
  fail "1.1 must forbid steps from assuming a request_id format"
fi

retry_rule=$(section_text '^### 1\.2')
if grep -q 'CONTINUOUS' <<<"$retry_rule" &&
   grep -qE '(任何|任一|任意).*(狀態|StepStatus).*停止.*重送|停止.*重送.*(任何|任一|任意).*(狀態|StepStatus)' <<<"$retry_rule" &&
   grep -qE '每隔? *(1 *秒|1000 *ms)' <<<"$retry_rule" &&
   grep -qE '(沿用|同一|相同).*request_id|request_id.*(不變|相同)' <<<"$retry_rule"; then
  pass "CONTINUOUS retries every second with the same request_id until any matching status"
else
  fail "contract must specify CONTINUOUS retries every second with the same request_id until any matching status"
fi

if grep -qE '每.*10 *次.*警告|警告.*每.*10 *次' <<<"$retry_rule"; then
  pass "CONTINUOUS warns every ten retries"
else
  fail "contract must specify a warning every ten CONTINUOUS retries"
fi

ch5=$(section_text '^## 5\.'; section_text '^### 5\.1'; section_text '^### 5\.2'; section_text '^### 5\.3')
for acc in step scheduler_node wiring_enabled input_buffer; do
  if grep -qE "(^|[^A-Za-z0-9_])${acc}\\(\\)" <<<"$ch5"; then
    pass "chapter 5 documents StepNode::$acc()"
  else
    fail "chapter 5 does not mention the accessor $acc()"
  fi
done

if section_text '^### 5\.2' | awk -F '|' '
  $2 ~ /CONTINUOUS/ && $2 ~ /request_id/ {
    if ($2 ~ /相同|同一/ && $3 ~ /忽略/ && $3 ~ /不呼叫/ &&
        $3 ~ /stop/ && $3 ~ /start/ && $3 ~ /不回報.*StepStatus/) same = 1
    if ($2 ~ /不同/ && $3 ~ /stop.*DONE.*STARTED.*start/) different = 1
  }
  END { exit !(same && different) }'; then
  pass "5.2 ignores repeated CONTINUOUS with the same request_id and restarts only for a different request_id"
else
  fail "5.2 must ignore same-request_id CONTINUOUS without hooks or StepStatus and restart only for a different request_id"
fi

ch3=$(section_text '^## 3\.')
for key in select_by default_branch branch; do
  if grep -qE "^\| *[^|]*\| *\`${key}\` *\|" <<<"$ch3"; then
    pass "chapter 3 table has key $key"
  else
    fail "chapter 3 table has no row for key \`$key\`"
  fi
done
prose3=$(grep -vE '^\|' <<<"$ch3")
rule_check() {
  local name=$1; shift
  local lines=$prose3 re
  for re in "$@"; do
    lines=$(grep -E -- "$re" <<<"$lines")
  done
  if [[ -n $lines ]]; then
    pass "chapter 3 states rule: $name"
  else
    fail "chapter 3 does not state rule: $name (one prose line matching: $*)"
  fi
}
rule_check "default_branch check" 'default_branch'
rule_check "default_branch without select_by is an error" \
  '`default_branch`' '`select_by`' '沒寫|未寫|沒有|省略|缺少' '錯誤'
rule_check "branch without select_by is an error" \
  '`branch`' '`select_by`' '沒寫|未寫|沒有|省略|缺少' '錯誤'
rule_check "empty select_by/default_branch/branch is an error" \
  '`select_by`' '`default_branch`' '`branch`' '空字串|不可為空|不可是空'
rule_check "branch step depending on another branch is an error" \
  '分支' '依賴' 'wire' 'after' '另一|其他|不同' '錯誤'
rule_check "realtime step with branch is an error" \
  'realtime' '`branch`' '錯誤'
rule_check "requested output outside the selected branch is rejected" \
  'output' '選到的分支' '拒絕'
if grep -qE "$(word_re skipped_inputs)" <<<"$ch5"; then
  pass "chapter 5 documents skipped_inputs (ONCE does not wait for those ports)"
else
  fail "chapter 5 does not mention skipped_inputs (ONCE does not wait for those ports, input() returns None)"
fi

for doc in "$DOC" README.md step/README.md; do
  if ! names=$(grep -nPo '(?<![A-Za-z0-9_/>~.}-])(?:/[A-Za-z0-9_]+)*/pipeline_scheduler(?![A-Za-z0-9_-]|(?:/[A-Za-z0-9_]+)*\.[A-Za-z0-9_])' "$doc"); then
    fail "$doc: cannot find a scheduler node or endpoint name"
  elif invalid=$(grep -vE '^[0-9]+:/vision/pipeline_scheduler(/|$)' <<<"$names"); then
    fail "$doc: expected /vision/pipeline_scheduler prefix, found $invalid"
  else
    pass "$doc: scheduler names use /vision/pipeline_scheduler"
  fi
done

if (( fails > 0 )); then
  echo "contract_doc: $fails check(s) failed"
  exit 1
fi
echo "contract_doc: all checks passed"
