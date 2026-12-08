#!/usr/bin/env bash
# Build pipeline_scheduler_msgs on ROS 2 Humble and check every interface
# field by field (issue #2, 第一刀 1; 接點 1; D47).
# Runs INSIDE the ros:humble container (see `just test-msgs`), cwd = repo root.
# build/ install/ log/ are written to the repo root (gitignored).
set -uo pipefail

PKG=pipeline_scheduler_msgs
fails=0
fail() { echo "FAIL: $*"; fails=$((fails + 1)); }
pass() { echo "ok:   $*"; }

# ROS setup scripts are not nounset-safe.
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

# Top-level lines of an interface definition: comments stripped, nested
# (indented) expansion dropped, whitespace normalised.
# $1 = interface (e.g. msg/StepStatus), $2 = section for srv: req|res|all
iface_lines() {
  local out
  if ! out=$(ros2 interface show "$PKG/$1" 2>&1); then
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

# expect_field <iface> <section> <name> <type...>  (any of the given types)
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

# expect_consts <iface> <type> <NAME...>: constants exist with that type and
# have pairwise distinct values (values themselves are not checked).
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

# expect_no_field <iface> <name>: no top-level field/constant with that name.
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

# expect_not_provisional <file under $PKG>: the source no longer says 暫定 / 待 S3.
expect_not_provisional() {
  if grep -qE '暫定|S3' "$PKG/$1"; then
    fail "$PKG/$1 still marked provisional (暫定/S3)"
  else
    pass "$PKG/$1 not marked provisional"
  fi
}

# --- msg/StepStatus -------------------------------------------------------
expect_field msg/StepStatus all request_id string
expect_field msg/StepStatus all step string
expect_field msg/StepStatus all state uint8
expect_consts msg/StepStatus uint8 STARTED DONE FAILED TIMEOUT SKIPPED
expect_field msg/StepStatus all detail string
expect_field msg/StepStatus all duration_ms uint32
expect_field msg/StepStatus all stamp builtin_interfaces/Time builtin_interfaces/msg/Time

# --- msg/WiringEntry / msg/Wiring ------------------------------------------
expect_field msg/WiringEntry all step string
expect_no_field msg/WiringEntry module
expect_field msg/WiringEntry all port string
expect_field msg/WiringEntry all topic string
expect_field msg/Wiring all entries \
  "WiringEntry[]" "$PKG/WiringEntry[]" "$PKG/msg/WiringEntry[]"

# --- msg/StepCommand --------------------------------------------------------
expect_field msg/StepCommand all request_id string
expect_field msg/StepCommand all step string
expect_field msg/StepCommand all mode uint8
expect_consts msg/StepCommand uint8 ONCE CONTINUOUS STOP
expect_field msg/StepCommand all params \
  "diagnostic_msgs/KeyValue[]" "diagnostic_msgs/msg/KeyValue[]"
# Time this step may take (min of step timeout and request remaining time);
# a ONCE waits for its paired inputs at most this long.
expect_field msg/StepCommand all timeout_ms uint32
expect_not_provisional msg/StepCommand.msg

# --- srv/Run ----------------------------------------------------------------
expect_field srv/Run req pipeline string
expect_field srv/Run req outputs "string[]"
expect_field srv/Run req deadline_ms uint32
expect_field srv/Run req params \
  "diagnostic_msgs/KeyValue[]" "diagnostic_msgs/msg/KeyValue[]"
expect_not_provisional srv/Run.srv
expect_field srv/Run res request_id string
expect_field srv/Run res accepted bool
expect_field srv/Run res reason string

if (( fails > 0 )); then
  echo "msgs_humble: $fails check(s) failed"
  exit 1
fi
echo "msgs_humble: all checks passed"
