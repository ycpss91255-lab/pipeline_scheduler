#!/usr/bin/env bash
set +u
for _setup in "/opt/ros/${ROS_DISTRO:-humble}/setup.bash" /opt/pipeline_scheduler/install/setup.bash; do
  if [[ -r $_setup ]]; then
    # shellcheck disable=SC1090
    . "$_setup" --
  fi
done
unset _setup
set -u
