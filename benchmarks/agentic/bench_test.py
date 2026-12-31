#!/usr/bin/env python3
"""What `bench.py` does not count against a frozen solution, and that it counts everything else. Compiles nothing."""
import json, os, sys, unittest
from pathlib import Path

os.environ["SCION_BENCH_UNFROZEN"] = "1"  # Nothing is graded here.
sys.path.insert(0, str(Path(__file__).resolve().parent))
import bench

BROKEN = ("word_broken", "reflex", False)
KINDS = {"word_broken"}


def report(*found, perf=True, observed=1):
    violations = [{"kind": kind, "tier": tier, "justified": justified} for kind, tier, justified in found]
    blocking = sum(tier == "floor" or (tier == "reflex" and not justified) for _, tier, justified in found)
    return json.dumps({"violations": violations, "total_violations": blocking, "parity": {"passed": True}, "interaction": {"passed": True},
                       "perf": {"passed": perf}, "routes": {"observed": ["home"] * observed, "requested": ["home"]}})


class YoungerRules(unittest.TestCase):
    def test_a_younger_rule_alone_is_not_counted(self):
        self.assertTrue(bench.refused_by_younger_rules_alone(report(BROKEN), KINDS))
        self.assertTrue(bench.refused_by_younger_rules_alone(report(BROKEN, ("text_contrast", "reflex", True), ("alignment", "finish", False)), KINDS))

    def test_everything_else_is(self):
        for name, out in {
            "a fault the tasks were written for": report(BROKEN, ("touch_target_too_small", "floor", False)),
            "a frame over its budget": report(BROKEN, perf=False),
            "a screen that was not seen": report(BROKEN, observed=0),
            "a report without a finding": report(),
            "no report": "error: could not compile",
        }.items():
            with self.subTest(name):
                self.assertFalse(bench.refused_by_younger_rules_alone(out, KINDS))

    def test_without_one_it_is_counted(self):
        self.assertFalse(bench.refused_by_younger_rules_alone(report(BROKEN), ()))

    def test_each_names_a_solution_there_is(self):
        for case in bench.YOUNGER_RULES:
            task, solution = case.split("/", 1)
            self.assertTrue((bench.TASKS / task / solution).is_dir(), case)


if __name__ == "__main__":
    unittest.main()
