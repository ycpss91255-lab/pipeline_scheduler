#!/usr/bin/env bash
set -euo pipefail

exec python3 - <<'PY'
import glob, os, shlex, sys
import yaml

fails = []
def fail(msg): fails.append(msg); print(f"FAIL: {msg}")
def ok(msg): print(f"ok:   {msg}")
def check(cond, msg, why=""):
    (ok(msg) if cond else fail(msg + (f" ({why})" if why else "")))

MAIN = ".github/workflows/main.yaml"
OLD = ".github/workflows/gate.yml"

check(not os.path.exists(OLD), f"{OLD} removed", "old hand-written gate workflow still present")

MON = ".github/workflows/base-version-monitor.yaml"
MON_SCRIPT = ".base/dist/script/base/check-base-version.sh"
mon = None
if not os.path.isfile(MON):
    fail(f"{MON} missing")
else:
    with open(MON, encoding="utf-8") as fh:
        try:
            mon = yaml.safe_load(fh) or {}
        except yaml.YAMLError as e:
            fail(f"{MON}: invalid YAML: {e}")
if isinstance(mon, dict):
    ok(f"{MON} present")
    check(mon.get("name") == "Base Version Monitor", f"{MON}: name `Base Version Monitor`", f"got {mon.get('name')!r}")
    mon_on = mon.get("on", mon.get(True))
    if not isinstance(mon_on, dict):
        mon_on = {}
    crons = [s.get("cron") for s in (mon_on.get("schedule") or []) if isinstance(s, dict)]
    check(crons == ["37 5 * * 1"], f"{MON}: on.schedule cron '37 5 * * 1'", f"got {crons!r}")
    check("workflow_dispatch" in mon_on, f"{MON}: on.workflow_dispatch", "missing")
    check(set(mon_on) == {"schedule", "workflow_dispatch"}, f"{MON}: only schedule and workflow_dispatch triggers",
          f"got {sorted(map(str, mon_on))!r}")
    perms = mon.get("permissions")
    check(perms == {"contents": "read", "issues": "write"}, f"{MON}: permissions contents read, issues write",
          f"got {perms!r}")
    mjobs = mon.get("jobs") or {}
    mjob = mjobs.get("check") if isinstance(mjobs, dict) else None
    if not isinstance(mjob, dict):
        fail(f"{MON}: job `check` missing")
    else:
        ok(f"{MON}: job `check`")
        check(mjob.get("runs-on") == "ubuntu-latest", f"{MON}: job `check` runs-on ubuntu-latest",
              f"got {mjob.get('runs-on')!r}")
        msteps = [s for s in (mjob.get("steps") or []) if isinstance(s, dict)]
        check(any(s.get("uses") == "actions/checkout@v7" for s in msteps), f"{MON}: job `check` uses actions/checkout@v7")
        runs = [s for s in msteps if str(s.get("run", "")).strip() == f"./{MON_SCRIPT} run"]
        check(len(runs) == 1, f"{MON}: job `check` runs `./{MON_SCRIPT} run`")
        if runs:
            env = runs[0].get("env") or {}
            check(str(env.get("GH_TOKEN", "")).replace(" ", "") == "${{github.token}}",
                  f"{MON}: GH_TOKEN from github.token", f"got {env.get('GH_TOKEN')!r}")
            check(str(env.get("GH_REPO", "")).replace(" ", "") == "${{github.repository}}",
                  f"{MON}: GH_REPO from github.repository", f"got {env.get('GH_REPO')!r}")
check(os.path.isfile(MON_SCRIPT) and os.access(MON_SCRIPT, os.X_OK), f"{MON_SCRIPT} present and executable")

if not os.path.isfile(MAIN):
    fail(f"{MAIN} missing")
    print(f"ci_gate: {len(fails)} check(s) failed")
    sys.exit(1)

with open(MAIN, encoding="utf-8") as fh:
    try:
        wf = yaml.safe_load(fh) or {}
    except yaml.YAMLError as e:
        fail(f"{MAIN}: invalid YAML: {e}")
        sys.exit(1)
jobs = wf.get("jobs") or {}
if not isinstance(jobs, dict):
    jobs = {}

for f in sorted(glob.glob(".github/workflows/*.yml") + glob.glob(".github/workflows/*.yaml")):
    if os.path.normpath(f) == os.path.normpath(MAIN):
        continue
    with open(f, encoding="utf-8") as fh:
        try:
            other = yaml.safe_load(fh) or {}
        except yaml.YAMLError:
            continue
    if "gate" in ((other.get("jobs") or {}) if isinstance(other, dict) else {}):
        fail(f"{f}: also defines job `gate` (must live only in {MAIN})")

on = wf.get("on", wf.get(True))
if isinstance(on, str):
    on = {on: None}
elif isinstance(on, list):
    on = {k: None for k in on}
elif not isinstance(on, dict):
    on = {}
for trig in ("pull_request", "merge_group"):
    check(trig in on, f"{MAIN}: on.{trig}", "missing")
push = on.get("push")
branches = push.get("branches") if isinstance(push, dict) else None
if isinstance(branches, str):
    branches = [branches]
check("push" in on and bool(branches) and "main" in branches,
      f"{MAIN}: on.push.branches includes main", f"got {branches!r}")

def as_list(v):
    if v is None:
        return []
    return [v] if isinstance(v, str) else list(v)

trust = jobs.get("merge-group-trust")
if not isinstance(trust, dict):
    fail(f"{MAIN}: job `merge-group-trust` missing")
else:
    ok(f"{MAIN}: job `merge-group-trust`")
    same = (trust.get("outputs") or {}).get("same_repo")
    check(str(same) == "true", f"{MAIN}: merge-group-trust outputs same_repo 'true'", f"got {same!r}")

build = jobs.get("call-docker-build")
if not isinstance(build, dict):
    fail(f"{MAIN}: job `call-docker-build` missing")
else:
    ok(f"{MAIN}: job `call-docker-build`")
    uses = str(build.get("uses", ""))
    check(uses.startswith("ycpss91255-lab/base/.github/workflows/build-worker.yaml@"),
          f"{MAIN}: call-docker-build uses base build-worker.yaml", f"got {uses!r}")
    w = build.get("with") or {}
    check(w.get("image_name") == "pipeline_scheduler",
          f"{MAIN}: call-docker-build image_name pipeline_scheduler", f"got {w.get('image_name')!r}")
    mg = str(w.get("merge_group_same_repo", "")).replace(" ", "")
    check(mg == "${{needs.merge-group-trust.outputs.same_repo}}",
          f"{MAIN}: call-docker-build merge_group_same_repo from merge-group-trust", f"got {w.get('merge_group_same_repo')!r}")
    check("merge-group-trust" in as_list(build.get("needs")),
          f"{MAIN}: call-docker-build needs merge-group-trust")
    build_args = str(w.get("build_args", "")).split()
    check("BASE_IMAGE=ros:humble-ros-base" in build_args,
          f"{MAIN}: call-docker-build build_args BASE_IMAGE=ros:humble-ros-base", f"got {w.get('build_args')!r}")

tags = push.get("tags") if isinstance(push, dict) else None
if isinstance(tags, str):
    tags = [tags]
check(bool(tags) and "v*" in tags, f"{MAIN}: on.push.tags includes 'v*'", f"got {tags!r}")

def worker_ref(j):
    return str(j.get("uses", "")).rpartition("@")[2] if isinstance(j, dict) else ""

def jobs_using(worker):
    prefix = f"ycpss91255-lab/base/.github/workflows/{worker}@"
    return {k: v for k, v in jobs.items() if isinstance(v, dict) and str(v.get("uses", "")).startswith(prefix)}

build_ref = worker_ref(build)

pubs = jobs_using("publish-worker.yaml")
check(len(pubs) == 1, f"{MAIN}: exactly one job uses base publish-worker.yaml", f"got {sorted(pubs)!r}")
for name, pub in pubs.items():
    check(worker_ref(pub) == build_ref and bool(build_ref),
          f"{MAIN}: {name} publish-worker pinned to the build-worker ref", f"got {worker_ref(pub)!r} vs {build_ref!r}")
    cond = str(pub.get("if", "")).replace(" ", "")
    check("startsWith(github.ref,'refs/tags/v')" in cond,
          f"{MAIN}: {name} runs only on v* tags", f"got if {pub.get('if')!r}")
    check("call-docker-build" in as_list(pub.get("needs")), f"{MAIN}: {name} needs call-docker-build")
    perms = pub.get("permissions")
    check(isinstance(perms, dict) and perms.get("packages") == "write" and perms.get("contents") == "read",
          f"{MAIN}: {name} permissions contents read, packages write", f"got {perms!r}")
    pw = pub.get("with") or {}
    check(pw.get("image_name") == "pipeline_scheduler",
          f"{MAIN}: {name} image_name pipeline_scheduler", f"got {pw.get('image_name')!r}")
    check(pw.get("target") == "runtime", f"{MAIN}: {name} target runtime", f"got {pw.get('target')!r}")
    plats = sorted(p.strip() for p in str(pw.get("platforms", "")).split(",") if p.strip())
    check(plats == ["linux/amd64", "linux/arm64"],
          f"{MAIN}: {name} platforms linux/amd64,linux/arm64", f"got {pw.get('platforms')!r}")
    check("BASE_IMAGE=ros:humble-ros-base" in str(pw.get("build_args", "")).split(),
          f"{MAIN}: {name} build_args BASE_IMAGE=ros:humble-ros-base", f"got {pw.get('build_args')!r}")

rels = jobs_using("release-worker.yaml")
check(len(rels) == 1, f"{MAIN}: exactly one job uses base release-worker.yaml", f"got {sorted(rels)!r}")
for name, rel in rels.items():
    check(worker_ref(rel) == build_ref and bool(build_ref),
          f"{MAIN}: {name} release-worker pinned to the build-worker ref", f"got {worker_ref(rel)!r} vs {build_ref!r}")
    cond = str(rel.get("if", "")).replace(" ", "")
    check("startsWith(github.ref,'refs/tags/" in cond,
          f"{MAIN}: {name} runs only on tags", f"got if {rel.get('if')!r}")
    perms = rel.get("permissions")
    check(perms == {"contents": "write"}, f"{MAIN}: {name} permissions contents write only", f"got {perms!r}")
    rw = rel.get("with") or {}
    check(rw.get("archive_name_prefix") == "pipeline_scheduler",
          f"{MAIN}: {name} archive_name_prefix pipeline_scheduler", f"got {rw.get('archive_name_prefix')!r}")
check(os.path.isfile("doc/changelog/CHANGELOG.md"), "doc/changelog/CHANGELOG.md present",
      "release-worker uses it as the release body")

job = jobs.get("gate")
if not isinstance(job, dict):
    fail(f"{MAIN}: job `gate` missing")
    print(f"ci_gate: {len(fails)} check(s) failed")
    sys.exit(1)
ok(f"{MAIN}: job `gate`")
check(job.get("name", "gate") == "gate", f"{MAIN}: job `gate` check name is `gate`", f"got {job.get('name')!r}")
check("call-docker-build" in as_list(job.get("needs")), f"{MAIN}: job `gate` needs call-docker-build")
for name in list(pubs) + list(rels):
    check(name not in as_list(job.get("needs")), f"{MAIN}: job `gate` does not need {name}",
          "tag-only jobs are skipped on PRs")
check("always()" in str(job.get("if", "")), f"{MAIN}: job `gate` runs if: always()",
      "a skipped required check counts as passing")

steps = [s for s in (job.get("steps") or []) if isinstance(s, dict)]
check(any("needs." in str(s.get("run", "")) + str(s.get("env", "")) and ".result" in str(s.get("run", "")) + str(s.get("env", ""))
          for s in steps),
      f"{MAIN}: job `gate` fails when a needed job did not succeed", "no step checks needs.*.result")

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

for recipe in ("test", "lint"):
    check(any("run" in s and runs_just(s["run"], recipe) for s in steps),
          f"{MAIN}: job `gate` runs `just {recipe}`")

checkouts = [s for s in steps if str(s.get("uses", "")).startswith("actions/checkout@")]
if not checkouts:
    fail(f"{MAIN}: job `gate` has no actions/checkout step")
for s in checkouts:
    depth = (s.get("with") or {}).get("fetch-depth")
    check(str(depth) == "0", f"{MAIN}: job `gate` checkout fetches full history (fetch-depth: 0)",
          f"needed for the .base subtree check, got {depth!r}")

if fails:
    print(f"ci_gate: {len(fails)} check(s) failed")
    sys.exit(1)
print("ci_gate: all checks passed")
PY
