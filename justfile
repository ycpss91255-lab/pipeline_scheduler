# Interim test entry (parallel mode): plain Docker images until the
# ros_node-rs template (ros_node-rs#1) lands. Everything runs in Docker.

rust_image := "rust:1-bookworm"
ros_image := "ros:humble"
# Humble + Rust 1.85 + colcon + rosidl_generator_rs (ros_node-rs shared image)
ros_rust_image := "ghcr.io/ycpss91255-lab/ros_node-rs:main-rust-base"
ws := justfile_directory()

default:
    @just --list

# All tests
test: test-comments test-rust test-msgs test-doc test-ci test-ros

test-comments:
    docker run --rm -u "$(id -u):$(id -g)" -v "{{ws}}:/work" -w /work \
      {{rust_image}} bash test/no_comments.sh

# cargo test for the pure-Rust crates (core, contract) inside Docker
test-rust *args:
    docker run --rm -u "$(id -u):$(id -g)" -v "{{ws}}:/work" -w /work \
      -e CARGO_HOME=/work/.cargo-home -e CARGO_TARGET_DIR=/work/target \
      {{rust_image}} cargo test --workspace {{args}}

# Build pipeline_scheduler_msgs on ROS 2 Humble and check its interfaces, inside Docker
test-msgs:
    docker run --rm -u "$(id -u):$(id -g)" -v "{{ws}}:/work" -w /work \
      -e HOME=/tmp -e ROS_LOG_DIR=/tmp/ros_log \
      {{ros_image}} bash test/msgs_humble.sh

# doc/contract.md covers the four contract items and every msg/srv field, inside Docker
test-doc:
    docker run --rm -u "$(id -u):$(id -g)" -v "{{ws}}:/work" -w /work \
      {{rust_image}} bash test/contract_doc.sh

# CI workflow defines job `gate` (pull_request, merge_group, push to main) running `just test`, inside Docker
test-ci:
    docker run --rm -u "$(id -u):$(id -g)" -v "{{ws}}:/work" -w /work \
      {{ros_image}} bash test/ci_gate.sh

# ROS crates (step/): colcon build pipeline_scheduler_msgs, check its Rust bindings, cargo test, inside Docker
test-ros *args:
    docker run --rm -u "$(id -u):$(id -g)" -v "{{ws}}:/work" -w /work \
      -e HOME=/tmp -e ROS_LOG_DIR=/tmp/ros_log \
      -e CARGO_HOME=/work/.ros_ws/cargo-home \
      {{ros_rust_image}} bash test/ros_rust.sh {{args}}
