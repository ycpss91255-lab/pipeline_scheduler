# Interim test entry (parallel mode): plain Docker images until the
# ros_node-rs template (ros_node-rs#1) lands. Everything runs in Docker.

rust_image := "rust:1-bookworm"
ws := justfile_directory()

default:
    @just --list

# All tests
test: test-rust

# cargo test for the pure-Rust crates (core, contract) inside Docker
test-rust *args:
    docker run --rm -u "$(id -u):$(id -g)" -v "{{ws}}:/work" -w /work \
      -e CARGO_HOME=/work/.cargo-home -e CARGO_TARGET_DIR=/work/target \
      {{rust_image}} cargo test --workspace {{args}}
