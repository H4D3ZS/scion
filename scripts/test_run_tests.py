import importlib.util
import json
import pathlib
import tempfile
import unittest

spec = importlib.util.spec_from_file_location("run_tests", pathlib.Path(__file__).with_name("run-tests.py"))
run_tests = importlib.util.module_from_spec(spec)
spec.loader.exec_module(run_tests)

OUTPUT = """
running 3 tests
test a ... ok
test b ... ignored, slow: builds an app
test c - (line 8) ... ignored
test result: ok. 1 passed; 0 failed; 2 ignored; 0 measured; 4 filtered out; finished in 0.01s
"""


class RunTests(unittest.TestCase):
    def test_counts_and_reasons(self):
        found = run_tests.summarize(OUTPUT.splitlines())
        self.assertEqual((found["discovered"], found["executed"], found["ignored"]), (7, 1, 2))
        self.assertEqual([t["reason"] for t in found["ignored_tests"]], ["slow: builds an app", "none given"])
        self.assertEqual(run_tests.problems(found, 1), [])
        self.assertEqual(len(run_tests.problems(found, 2)), 1)

    def test_an_empty_selection_is_a_failure(self):
        empty = "running 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 9 filtered out\n"
        self.assertTrue(run_tests.problems(run_tests.summarize(empty.splitlines()), 1))
        self.assertTrue(run_tests.problems(run_tests.summarize([]), 1))

    def test_a_failure_is_kept_with_what_it_said(self):
        output = """
running 2 tests
test cache::a ... FAILED
test b ... ok

failures:

---- cache::a stdout ----

thread 'cache::a' (1) panicked at src/cache.rs:1297:9:
  left: 0
 right: 2


failures:
    cache::a

test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
"""
        failed = run_tests.failed_tests(output.splitlines())
        self.assertEqual([f["test"] for f in failed], ["cache::a"])
        self.assertTrue(failed[0]["output"].endswith("  left: 0\n right: 2"), failed)
        self.assertEqual(run_tests.failed_tests(OUTPUT.splitlines()), [])
        with tempfile.TemporaryDirectory() as directory:
            log = pathlib.Path(directory, "target", "failures.jsonl")
            for commit in ("one", "two"):
                run_tests.record(log, failed, {"commit": commit})
            kept = [json.loads(line) for line in log.read_text().splitlines()]
        self.assertEqual([(k["commit"], k["test"]) for k in kept], [("one", "cache::a"), ("two", "cache::a")])

    def test_a_binary_that_died_is_a_failure(self):
        died = OUTPUT + "\nrunning 5 tests\ntest d ... ok\n"
        self.assertTrue(run_tests.problems(run_tests.summarize(died.splitlines()), 1))


if __name__ == "__main__":
    unittest.main()
