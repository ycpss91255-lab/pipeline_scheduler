import json
import sys
from pathlib import Path

try:
    import tomllib
except ImportError:
    import tomli as tomllib


def compare(expected, actual):
    passed = True
    lines = []

    def check(name, got, want, tolerance=None):
        nonlocal passed
        if tolerance is None:
            match = got == want
        else:
            match = got is not None and abs(got - want) <= tolerance
        passed &= match
        margin = "exact" if tolerance is None else f"±{tolerance} ms"
        lines.append(f"{'PASS' if match else 'FAIL'} {name}: actual={got!r} expected={want!r} tolerance={margin}")

    for key in ("config_exit", "config_errors", "accepted"):
        check(key, actual[key], expected[key])
    check("request_id_nonempty", bool(actual["request_id"]), expected["request_id_nonempty"])
    for key in ("output", "action_log", "unknown_accepted"):
        check(key, actual[key], expected[key])
    for step, duration in expected["duration_ms"].items():
        check(f"duration_ms.{step}", actual["duration_ms"].get(step), duration, expected["tolerance_ms"])
    print(*lines, sep="\n")
    return passed


if __name__ == "__main__":
    try:
        want, got = sys.argv[1:]
        expected = tomllib.loads(Path(want).read_text())
        actual = json.loads(Path(got).read_text())
        passed = compare(expected, actual)
    except (OSError, ValueError, KeyError, TypeError, AttributeError, OverflowError) as error:
        print(f"Invalid E2E input: {error}")
        passed = False
    print("E2E PASS" if passed else "E2E FAIL")
    sys.exit(0 if passed else 1)
