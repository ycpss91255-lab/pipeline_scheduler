import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path


OUTPUT = "b(a(hello;level=3))"
EXPECTED = """
config_exit = 1
config_errors = 2
accepted = true
request_id_nonempty = true
output = "b(a(hello;level=3))"
action_log = ["a STARTED", "a DONE", "b STARTED", "b DONE"]
unknown_accepted = false
duration_ms = { a = 20, b = 30 }
tolerance_ms = 5
"""


class E2E(unittest.TestCase):
    def test_example(self):
        with self.subTest(item="just e2e"):
            recipe = subprocess.run(["just", "--show", "e2e"], capture_output=True, text=True)
            self.assertEqual(recipe.returncode, 0, recipe.stderr)
        with self.subTest(item="example/expected.toml"):
            self.assertTrue(Path("example/expected.toml").is_file(), "missing example/expected.toml")
        with self.subTest(item="README.md"):
            readme = Path("README.md").read_text()
            self.assertTrue("just e2e" in readme and "E2E PASS" in readme,
                            "README.md must document just e2e and E2E PASS")

    def test_e2e_no_exit_message(self):
        recipe = subprocess.run(["just", "--show", "e2e"], check=True, capture_output=True, text=True)
        self.assertIn("[no-exit-message]", recipe.stdout.splitlines())

    def actual(self, a_ms=20):
        return {
            "config_exit": 1,
            "config_errors": 2,
            "accepted": True,
            "request_id": "req-001",
            "output": OUTPUT,
            "action_log": ["a STARTED", "a DONE", "b STARTED", "b DONE"],
            "unknown_accepted": False,
            "duration_ms": {"a": a_ms, "b": 30},
        }

    def run_compare(self, expected, actual_json):
        with tempfile.TemporaryDirectory(dir=".") as directory:
            want = Path(directory) / "expected.toml"
            got = Path(directory) / "actual.json"
            want.write_text(expected)
            if actual_json is not None:
                got.write_text(actual_json)
            return subprocess.run(
                [sys.executable, "script/local/e2e_compare.py", want, got],
                capture_output=True, text=True, timeout=10,
            )

    def compare(self, expected=EXPECTED, a_ms=20):
        result = self.run_compare(expected, json.dumps(self.actual(a_ms)))
        lines = result.stdout.splitlines()
        self.assertTrue(lines, result.stderr)
        return result.returncode, lines

    def test_compare_input_errors(self):
        missing_output = self.actual()
        del missing_output["output"]
        for case, expected, actual_json in (
            ("missing actual.json", EXPECTED, None),
            ("invalid JSON", EXPECTED, "{"),
            ("missing output", EXPECTED, json.dumps(missing_output)),
            ("invalid TOML", "output = [", json.dumps(self.actual())),
        ):
            with self.subTest(case=case):
                result = self.run_compare(expected, actual_json)
                self.assertEqual(result.returncode, 1, result.stderr)
                self.assertEqual(result.stdout.splitlines()[-1:], ["E2E FAIL"], result.stderr)
                self.assertNotIn("Traceback", result.stderr)

    def test_match(self):
        code, lines = self.compare()
        self.assertEqual(lines[-1], "E2E PASS")
        self.assertEqual(code, 0)
        self.assertTrue(any(line.count(OUTPUT) >= 2 for line in lines[:-1]), lines)

    def test_wrong_expected_output(self):
        code, lines = self.compare(EXPECTED.replace(OUTPUT, "wrong"))
        self.assertEqual(lines[-1], "E2E FAIL")
        self.assertNotEqual(code, 0)
        self.assertTrue(any("output" in line and OUTPUT in line and "wrong" in line
                            and "FAIL" in line for line in lines[:-1]), lines)

    def test_duration_tolerance(self):
        for ms in (14, 15, 25, 26):
            with self.subTest(a_ms=ms):
                code, lines = self.compare(a_ms=ms)
                within = 15 <= ms <= 25
                self.assertEqual(lines[-1], "E2E PASS" if within else "E2E FAIL")
                self.assertEqual(code == 0, within)


if __name__ == "__main__":
    unittest.main(verbosity=2)
