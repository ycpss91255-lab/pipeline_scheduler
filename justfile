rust_image := "rust:1-bookworm"
ros_image := "ros:humble"
ros_rust_image := "ghcr.io/ycpss91255-lab/ros_node-rs:main-rust-base"
ws := justfile_directory()

default:
    @just --list

test: test-comments test-rust test-msgs test-doc test-ci test-base test-ros

lint:
    net="ps-lint-$$" && docker network create "$net" >/dev/null && \
    trap 'docker network rm "$net" >/dev/null' EXIT && trap 'exit 130' INT TERM && \
    docker run --rm --network "$net" -u "$(id -u):$(id -g)" -v "{{ws}}:/work" -w /work \
      -e HOME=/tmp -e ROS_LOG_DIR=/tmp/ros_log \
      -e CARGO_HOME=/work/.ros_ws/cargo-home \
      {{ros_rust_image}} bash script/local/lint.sh

test-comments:
    docker run --rm -u "$(id -u):$(id -g)" -v "{{ws}}:/work" -w /work \
      {{rust_image}} bash test/no_comments.sh

test-rust *args:
    docker run --rm -u "$(id -u):$(id -g)" -v "{{ws}}:/work" -w /work \
      -e CARGO_HOME=/work/.cargo-home -e CARGO_TARGET_DIR=/work/target \
      {{rust_image}} cargo test --workspace {{args}}

test-msgs:
    docker run --rm -u "$(id -u):$(id -g)" -v "{{ws}}:/work" -w /work \
      -e HOME=/tmp -e ROS_LOG_DIR=/tmp/ros_log \
      {{ros_image}} bash test/msgs_humble.sh

test-doc:
    docker run --rm -u "$(id -u):$(id -g)" -v "{{ws}}:/work" -w /work \
      {{rust_image}} bash test/contract_doc.sh

test-ci:
    docker run --rm -u "$(id -u):$(id -g)" -v "{{ws}}:/work" -w /work \
      {{ros_image}} bash test/ci_gate.sh

test-base:
    gd="$(git rev-parse --path-format=absolute --git-common-dir)" && \
    docker run --rm -u "$(id -u):$(id -g)" -v "{{ws}}:/work" -v "$gd:$gd:ro" -w /work \
      -e HOME=/tmp -e GIT_CONFIG_COUNT=1 -e GIT_CONFIG_KEY_0=safe.directory -e GIT_CONFIG_VALUE_0='*' \
      {{ros_image}} bash test/base_structure.sh

test-ros *args:
    net="ps-test-ros-$$" && docker network create "$net" >/dev/null && \
    trap 'docker network rm "$net" >/dev/null' EXIT && trap 'exit 130' INT TERM && \
    docker run --rm --network "$net" -u "$(id -u):$(id -g)" -v "{{ws}}:/work" -w /work \
      -e HOME=/tmp -e ROS_LOG_DIR=/tmp/ros_log \
      -e CARGO_HOME=/work/.ros_ws/cargo-home \
      {{ros_rust_image}} bash test/ros_rust.sh {{args}}

test-isolation *args:
    bash test/isolation.sh {{args}}
