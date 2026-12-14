#!/usr/bin/env bash
set -uo pipefail
rustup component add rustfmt >/dev/null 2>&1 || exit 1
rc=0
while IFS= read -r manifest; do
  dir=$(dirname "$manifest")
  echo "cargo fmt --all --check: $dir"
  (cd "$dir" && cargo fmt --all --check) || rc=1
done < <(find . \( -path ./target -o -path ./.cargo-home -o -path ./.ros_ws -o -path ./.git \) -prune -o -name Cargo.toml -print | sort | xargs grep -l '^\[workspace\]')
exit $rc
