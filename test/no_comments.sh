#!/usr/bin/env bash
set -uo pipefail
python3 test/no_comments.py selftest test/fixtures/no_comments || exit 1
python3 test/no_comments.py scan .
