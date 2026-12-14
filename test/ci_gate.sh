#!/usr/bin/env bash
set -euo pipefail

exec python3 - <<'PY'
import glob, shlex, sys
import yaml

fails = []
def fail(msg): fails.append(msg); print(f"FAIL: {msg}")
def ok(msg): print(f"ok:   {msg}")

files = sorted(glob.glob(".github/workflows/*.yml") + glob.glob(".github/workflows/*.yaml"))
if not files:
    print("FAIL: no workflow file in .github/workflows/")
    sys.exit(1)

gate = None
for f in files:
    with open(f, encoding="utf-8") as fh:
        try:
            wf = yaml.safe_load(fh)
        except yaml.YAMLError as e:
            fail(f"{f}: invalid YAML: {e}")
            continue
    jobs = (wf or {}).get("jobs") or {}
    if isinstance(jobs, dict) and "gate" in jobs:
        if gate:
            fail(f"job `gate` defined twice ({gate[0]}, {f})")
        else:
            gate = (f, wf, jobs["gate"])

if not gate:
    fail("no workflow in .github/workflows/ defines job `gate`")
    sys.exit(1)
f, wf, job = gate
ok(f"{f}: job `gate`")

on = wf.get("on", wf.get(True))
if isinstance(on, str):
    on = {on: None}
elif isinstance(on, list):
    on = {k: None for k in on}
elif not isinstance(on, dict):
    on = {}
for trig in ("pull_request", "merge_group"):
    (ok if trig in on else fail)(f"{f}: on.{trig}" + ("" if trig in on else " missing"))
push = on.get("push") if "push" in on else None
branches = (push or {}).get("branches") if isinstance(push, dict) else None
if isinstance(branches, str):
    branches = [branches]
if "push" not in on:
    fail(f"{f}: on.push missing")
elif not branches or "main" not in branches:
    fail(f"{f}: on.push.branches must include main (got {branches!r})")
else:
    ok(f"{f}: on.push.branches includes main")

def runs_just(script, recipe):
    for line in str(script).splitlines():
        try:
            toks = shlex.split(line, comments=True)
        except ValueError:
            toks = line.split()
        for i in range(len(toks) - 1):
            if toks[i] == "just" and toks[i + 1] == recipe:
                return True
    return False

steps = job.get("steps") or [] if isinstance(job, dict) else []
for recipe in ("test", "lint"):
    if any(isinstance(s, dict) and "run" in s and runs_just(s["run"], recipe) for s in steps):
        ok(f"{f}: job `gate` runs `just {recipe}`")
    else:
        fail(f"{f}: no step of job `gate` runs `just {recipe}`")

checkouts = [s for s in steps if isinstance(s, dict) and str(s.get("uses", "")).startswith("actions/checkout@")]
if not checkouts:
    fail(f"{f}: job `gate` has no actions/checkout step")
for s in checkouts:
    depth = (s.get("with") or {}).get("fetch-depth")
    if str(depth) == "0":
        ok(f"{f}: job `gate` checkout fetches full history (fetch-depth: 0)")
    else:
        fail(f"{f}: job `gate` checkout must fetch full history for the .base subtree check (fetch-depth: 0, got {depth!r})")

if fails:
    print(f"ci_gate: {len(fails)} check(s) failed")
    sys.exit(1)
print("ci_gate: all checks passed")
PY
