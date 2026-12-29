"""python3 -m unittest discover -s benchmarks/motion"""

import json
import unittest

import collect


def run(skip=(), status=None, done=True):
    status = status or {}
    lines = ['{"event":"start","schema":1,"platform":"test"}']
    counts = dict.fromkeys(collect.STATUSES, 0)
    for i in collect.SCENARIOS:
        if i not in skip:
            s = status.get(i, "pass")
            counts[s] += 1
            checks = [{"what": "w", "ok": s != "fail", "saw": 1}]
            lines.append(json.dumps({"id": i, "name": f"s{i}", "status": s, "checks": checks, "perf": {}}))
    if done:
        lines.append(json.dumps({"event": "done", **counts}))
    return [f"12:00 I app: SCION-ACCEPT {line}\n" for line in lines]


def reasons(lines, **flags):
    return collect.verdict(*collect.report(collect.parse(lines)), **flags)


class Collect(unittest.TestCase):
    def test_a_whole_green_run_passes(self):
        self.assertEqual(reasons(run()), [])

    def test_anything_missing_is_not_a_pass(self):
        self.assertTrue(reasons([]))
        self.assertTrue(reasons(run(skip=[7])))
        self.assertTrue(reasons(run(done=False)))

    def test_statuses(self):
        self.assertTrue(reasons(run(status={5: "fail"}), allow_not_run=True))
        self.assertTrue(reasons(run(status={12: "not_run"})))
        self.assertEqual(reasons(run(status={12: "not_run"}), allow_not_run=True), [])

    def test_only_the_last_run_counts(self):
        self.assertEqual(reasons(run(status={5: "fail"}) + run()), [])
        self.assertTrue(reasons(run() + run(done=False)))

    def test_the_table_says_how_many_views_were_compared(self):
        def last_cell(**fields):
            row = {"id": 3, "name": "exiting", "status": "pass", **fields}
            return collect.table({"scenarios": [row]}).splitlines()[1].split()[-1]

        self.assertEqual(last_cell(measured={"views_compared": 64}), "64")
        self.assertEqual(last_cell(measured={"views_compared": 0}), "0")
        self.assertEqual(last_cell(measured={"ghost_peak": 1}), "-")
        self.assertEqual(last_cell(), "-")

    def test_split_lines_join_and_cut_ones_are_an_error(self):
        parts = ['SCION-ACCEPT+ {"event":\n', 'other noise\n', 'SCION-ACCEPT "start"}\n']
        self.assertEqual(collect.parse(parts), [{"event": "start"}])
        with self.assertRaises(ValueError):
            collect.parse(parts[:1])
        with self.assertRaises(ValueError):
            collect.parse(['SCION-ACCEPT {"id":1,"na\n'])


if __name__ == "__main__":
    unittest.main()
