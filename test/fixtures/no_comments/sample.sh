#!/usr/bin/env bash
# shellcheck disable=SC2034
# a full-line comment
set -euo pipefail
url="http://example.com/#frag"
echo 'single # quoted'
echo "double # quoted"
echo foo#bar
n=$#
s=${url#http}
len=${#url}
hex=$((16#ff))
echo hi # trailing
echo $'ansi # c'
echo \# escaped
cat <<'TXT'
# data in heredoc
TXT
python3 - <<'PY'
x = "# not comment"
y = 1  # python comment in heredoc
PY
grep -q x <<<"# herestring"
multi="line one
# inside multi-line string"
echo "$multi$n$s$len$hex"
if grep -q a <<<"$multi" && grep -q b <<<"$multi"; then
  echo ok
fi
# after herestrings
python3 - <<'PY'
"""heredoc docstring"""
print("x")
PY
