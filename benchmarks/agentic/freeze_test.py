#!/usr/bin/env python3
"""freeze.py accepts the frozen setup and refuses each way out of it. Needs git, Cargo and the frozen binaries; compiles nothing, asks no model."""
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
RECORD = json.loads((HERE / "freeze/record.json").read_text())
HOME = str(Path.home())
FROZEN = Path(RECORD["worktree"].replace("~", HOME))
BINARY = RECORD["benches"]["bench-07"]["binary"].replace("~", HOME)
ENV = {k: v for k, v in os.environ.items() if not k.startswith("SCION_")} | {"PYTHONDONTWRITEBYTECODE": "1"}


def freeze(*args, **env):
    done = subprocess.run([sys.executable, str(HERE / "freeze.py"), *map(str, args)], env=ENV | env, capture_output=True, text=True)
    return done.returncode, done.stdout + done.stderr


class Freeze(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory(prefix="scion-freeze-test-")
        self.addCleanup(scratch.cleanup)
        self.tmp = Path(scratch.name).resolve()

    def clone(self):
        """A checkout of the frozen commit that a test may damage."""
        root = self.tmp / "clone"
        subprocess.run(["git", "clone", "-q", "--shared", "--no-checkout", str(FROZEN), str(root)], check=True)
        subprocess.run(["git", "-C", str(root), "checkout", "-q", RECORD["commit"]], check=True)
        return root

    def refused(self, got, why):
        self.assertEqual(got[0], 1, got[1])
        self.assertIn(why, got[1])

    def test_the_frozen_worktree_passes(self):
        code, out = freeze("check", "--framework", FROZEN)
        self.assertEqual(code, 0, out)

    def test_this_checkout_is_refused(self):
        self.refused(freeze("check", "--framework", HERE.parents[1]), "FAIL framework the app compiles")

    def test_the_worktree_without_a_framework_path_is_refused(self):
        self.refused(freeze("check", SCION_REPO=str(FROZEN), SCION_BIN=BINARY), "FAIL framework the app compiles")

    def test_the_worktree_with_a_framework_path_still_leaves_verify(self):
        got = freeze("check", SCION_REPO=str(FROZEN), SCION_SRC=str(FROZEN), SCION_BIN=BINARY, CARGO_FORK_AUTO_UPDATE="0")
        self.refused(got, "FAIL framework `scion verify` compiles")
        self.assertIn("ok   framework the app compiles", got[1])

    def test_an_edit_in_the_frozen_framework_is_refused(self):
        root = self.clone()
        self.assertEqual(freeze("check", "--framework", root)[0], 0)
        with open(root / "crates/scion-core/src/lib.rs", "a") as f:
            f.write("// edited\n")
        self.refused(freeze("check", "--framework", root), "FAIL framework the app compiles")

    def test_an_edited_task_is_refused(self):
        root = self.clone()
        with open(root / "benchmarks/agentic/tasks/repair/accept.rs", "a") as f:
            f.write("// edited\n")
        self.refused(freeze("check", "--framework", root), "changed: benchmarks/agentic/tasks/repair/accept.rs")

    def test_a_compiler_flag_is_refused(self):
        self.refused(freeze("check", RUSTFLAGS="-Copt-level=3"), "RUSTFLAGS is set")

    def guarded(self, *command):
        """`freeze.py grade` with another command in the place of the grader."""
        code = (f"import sys; sys.path.insert(0, {str(HERE)!r}); import freeze; from pathlib import Path; "
                f"freeze.enter(Path({str(FROZEN)!r}), Path({str(self.tmp / 'work')!r}), 'bench-07'); sys.exit(not freeze.guarded({list(map(str, command))!r}, 'bench-07'))")
        done = subprocess.run([sys.executable, "-B", "-c", code], env=ENV, capture_output=True, text=True)
        return done.returncode, done.stdout + done.stderr

    def test_a_run_that_changes_the_app_is_refused_afterwards(self):
        self.assertEqual(self.guarded("true")[0], 0)
        lock = self.tmp / "work/scion-local-bench-work/app/Cargo.lock"
        self.refused(self.guarded("sh", "-c", f"echo >> {lock}"), "discard the grades of this run")
        marker = self.tmp / "ran"
        self.refused(self.guarded("touch", marker), "is not the pinned one")
        self.assertFalse(marker.exists(), "a refused run must not start")

    def test_the_frozen_grader_is_what_starts(self):
        code, out = freeze("grade", "--work", self.tmp / "work", "--", "--help")
        self.assertEqual(code, 0, out)
        self.assertIn("grade.py --selftest-cargo", out)

    def test_grading_needs_a_self_test_against_the_frozen_framework(self):
        """grade.py itself would accept the receipt of a self-test against any framework."""
        self.refused(freeze("grade", "--work", self.tmp / "work", "--", "results/none", "--cargo"), "--selftest-cargo` first")

    def test_the_grader_cannot_be_given_another_app(self):
        code, out = freeze("grade", "--work", self.tmp / "work", "--", "--selftest-cargo", "--work", self.tmp / "other")
        self.assertNotEqual(code, 0)
        self.assertIn("give --work before --", out)

    def test_a_storage_wrapper_put_before_ours_is_refused(self):
        """aenv.sh puts another `cargo` first in PATH; the harness would then keep the live checkout."""
        self.assertEqual(self.guarded("true")[0], 0)
        work = self.tmp / "work"
        front = self.tmp / "front"
        front.mkdir()
        (front / "cargo").symlink_to(Path(HOME) / ".cargo/bin/cargo")
        got = freeze("check", SCION_REPO=str(FROZEN), SCION_SRC=str(FROZEN), SCION_BIN=BINARY, CARGO_FORK_AUTO_UPDATE="0", TMPDIR=str(work),
                     PATH=f"{front}:{work / 'bin'}:{ENV['PATH']}")
        self.refused(got, "FAIL framework `scion verify` compiles")

    def test_the_frozen_grader_cannot_import_the_live_bench(self):
        grader = Path(RECORD["benches"]["bench-07"]["root"].replace("~", HOME))
        code = f"import sys; sys.path.insert(0, {str(grader)!r}); import grade; print(grade.bench().__file__)"
        ask = lambda **env: subprocess.run([sys.executable, "-B", "-c", code], env=ENV | env, capture_output=True, text=True)
        live = ask(SCION_REPO=str(HERE.parents[1]))
        self.assertEqual(live.returncode, 1)
        self.assertIn("is not the frozen benchmark", live.stderr)
        self.assertIn(str(FROZEN), ask(SCION_REPO=str(FROZEN)).stdout)

    def test_score_records_the_framework_the_app_compiles(self):
        app = self.tmp / "app"
        subprocess.run([BINARY, "new", "app", "--dir", str(self.tmp)], env=ENV | {"SCION_SRC": str(FROZEN)}, check=True, capture_output=True)
        code = f"import sys; sys.path.insert(0, {str(HERE)!r}); import bench; from pathlib import Path; print(bench.framework_of(Path({str(app)!r})))"
        got = subprocess.run([sys.executable, "-B", "-c", code], env=ENV | {"SCION_BENCH_UNFROZEN": "1"}, capture_output=True, text=True)
        self.assertEqual(got.stdout.strip(), RECORD["commit"], got.stderr)


if __name__ == "__main__":
    unittest.main()
