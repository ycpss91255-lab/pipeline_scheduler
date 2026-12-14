#!/usr/bin/env bash
set -uo pipefail

PKG=pipeline_scheduler_msgs
fails=0
fail() { echo "FAIL: $*"; fails=$((fails + 1)); }
pass() { echo "ok:   $*"; }

set +u
# shellcheck disable=SC1091
source /opt/ros/humble/setup.bash
set -u

if [[ ! -f "$PKG/package.xml" ]]; then
  echo "FAIL: package $PKG not found ($PKG/package.xml missing)"
  exit 1
fi

if ! colcon build --base-paths "$PKG" --packages-select "$PKG" \
     --build-base build --install-base install; then
  echo "FAIL: colcon build of $PKG failed"
  exit 1
fi
if [[ ! -f install/setup.bash ]]; then
  echo "FAIL: install/setup.bash missing after build"
  exit 1
fi
set +u
# shellcheck disable=SC1091
source install/setup.bash
set -u

iface_lines() {
  local out
  if ! out=$(timeout --kill-after=5s 20s ros2 interface show "$PKG/$1" 2>&1); then
    echo "__MISSING__"
    return
  fi
  printf '%s\n' "$out" | awk -v sec="${2:-all}" '
    /^---/ { part++; next }
    sec == "req" && part != 0 { next }
    sec == "res" && part != 1 { next }
    /^[ \t]/ { next }
    { sub(/#.*/, ""); gsub(/[ \t]+/, " "); sub(/^ /, ""); sub(/ $/, "");
      sub(/ ?= ?/, "="); if ($0 != "") print }'
}

expect_field() {
  local iface=$1 sec=$2 name=$3; shift 3
  local lines t
  lines=$(iface_lines "$iface" "$sec")
  if [[ $lines == "__MISSING__" ]]; then
    fail "$iface ($sec): interface not found"; return
  fi
  for t in "$@"; do
    if grep -qxF "$t $name" <<<"$lines"; then
      pass "$iface ($sec): $t $name"; return
    fi
  done
  fail "$iface ($sec): field '$name' of type $* not found; got: $(tr '\n' ';' <<<"$lines")"
}

expect_consts() {
  local iface=$1 type=$2; shift 2
  local lines n v values=()
  lines=$(iface_lines "$iface" all)
  if [[ $lines == "__MISSING__" ]]; then
    fail "$iface: interface not found (constants $*)"; return
  fi
  for n in "$@"; do
    v=$(grep -E "^$type $n=" <<<"$lines" | head -1 | cut -d= -f2-)
    if [[ -z $v ]]; then
      fail "$iface: constant '$type $n' not found"
    else
      pass "$iface: constant $type $n=$v"; values+=("$v")
    fi
  done
  if (( ${#values[@]} == $# )); then
    if [[ $(printf '%s\n' "${values[@]}" | sort -u | wc -l) -ne $# ]]; then
      fail "$iface: constants $* do not have distinct values (${values[*]})"
    else
      pass "$iface: constants $* distinct"
    fi
  fi
}

expect_no_field() {
  local lines
  lines=$(iface_lines "$1" all)
  if [[ $lines == "__MISSING__" ]]; then
    fail "$1: interface not found"; return
  fi
  if grep -qE "^[^ ]+ $2(=|$)" <<<"$lines"; then
    fail "$1: field '$2' must be gone"
  else
    pass "$1: no field $2"
  fi
}

expect_not_provisional() {
  if grep -qE '暫定|S3' "$PKG/$1"; then
    fail "$PKG/$1 still marked provisional (暫定/S3)"
  else
    pass "$PKG/$1 not marked provisional"
  fi
}

expect_field msg/StepStatus all request_id string
expect_field msg/StepStatus all step string
expect_field msg/StepStatus all state uint8
expect_consts msg/StepStatus uint8 STARTED DONE FAILED TIMEOUT SKIPPED
expect_field msg/StepStatus all detail string
expect_field msg/StepStatus all duration_ms uint32
expect_field msg/StepStatus all stamp builtin_interfaces/Time builtin_interfaces/msg/Time

expect_field msg/WiringEntry all step string
expect_no_field msg/WiringEntry module
expect_field msg/WiringEntry all port string
expect_field msg/WiringEntry all topic string
expect_field msg/Wiring all entries \
  "WiringEntry[]" "$PKG/WiringEntry[]" "$PKG/msg/WiringEntry[]"

expect_field msg/StepCommand all request_id string
expect_field msg/StepCommand all step string
expect_field msg/StepCommand all mode uint8
expect_consts msg/StepCommand uint8 ONCE CONTINUOUS STOP
expect_field msg/StepCommand all params \
  "diagnostic_msgs/KeyValue[]" "diagnostic_msgs/msg/KeyValue[]"
expect_field msg/StepCommand all timeout_ms uint32
expect_field msg/StepCommand all skipped_inputs "string[]"
expect_not_provisional msg/StepCommand.msg

expect_field srv/Run req pipeline string
expect_field srv/Run req outputs "string[]"
expect_field srv/Run req deadline_ms uint32
expect_field srv/Run req params \
  "diagnostic_msgs/KeyValue[]" "diagnostic_msgs/msg/KeyValue[]"
expect_not_provisional srv/Run.srv
expect_field srv/Run res request_id string
expect_field srv/Run res accepted bool
expect_field srv/Run res reason string

pkg_version=$(sed -n 's:.*<version>\(.*\)</version>.*:\1:p' "$PKG/package.xml" | head -1)
if [[ $pkg_version == 0.2.0 ]]; then
  pass "$PKG version $pkg_version"
else
  fail "$PKG version must be 0.2.0, got: ${pkg_version:-<none>}"
fi

if (( fails > 0 )); then
  echo "msgs_humble: $fails check(s) failed"
  exit 1
fi
echo "msgs_humble: all checks passed"
