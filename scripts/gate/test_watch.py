#!/usr/bin/env python3
"""round.sh and watch.py throw a round away for each reason they name, also when it was undone within seconds, and keep a
clean one. Each case has a scratch repository, a gate home and a compiler's name of its own, so they run side by side and
beside a real build. Nothing is compiled. About ten seconds.
"""
import json, os, pathlib, platform, shutil, subprocess, sys, tempfile, time, unittest
from concurrent.futures import ThreadPoolExecutor

HERE = pathlib.Path(__file__).resolve().parent
WHO = {"GIT_AUTHOR_NAME": "a", "GIT_AUTHOR_EMAIL": "a@example.com", "GIT_COMMITTER_NAME": "a", "GIT_COMMITTER_EMAIL": "a@example.com"}
# The stand-in for the gate: it writes its log as run.sh does, and "compiles" for a while.
RUN = '#!/bin/bash\nl=$SCION_GATE_HOME/logs/$1.log\n{ echo "=== own step"; (exec -a "$SCION_WATCH_BUILDERS" sleep 4); echo "=== exit 7"; } > "$l"\nsleep 1\nexit 7\n'


def case(what):
    home = pathlib.Path(tempfile.mkdtemp(prefix="scion-watch-test-")).resolve()
    builder = f"rustc-{home.name[-8:]}"
    env = {**os.environ, **WHO, "SCION_GATE_HOME": str(home / "gate"), "SCION_WATCH_BUILDERS": builder, "GIT_CONFIG_GLOBAL": "/dev/null", "PYTHONDONTWRITEBYTECODE": "1"}
    try:
        for d in ("logs", "bin"):
            (home / "gate" / d).mkdir(parents=True)
        (home / "gate/bin/scion-guard").write_text("a guard\n")
        (home / "gate/logs/guard.jsonl").write_text("")
        (home / "gate/jdk").write_text(os.environ.get("JAVA_HOME", "") + "\n")
        repo, tree = home / "main", home / "tree"

        def git(*args, at=repo):
            return subprocess.run(["git", *args], cwd=at, env=env, check=True, capture_output=True, text=True).stdout.strip()
        subprocess.run(["git", "init", "-q", "--object-format=sha256", str(repo)], env=env, check=True)
        (repo / "scripts/gate").mkdir(parents=True)
        for name, text in (("run.sh", RUN), ("full-gate.sh", "x\n")):
            (repo / "scripts/gate" / name).write_text(text)
            (repo / "scripts/gate" / name).chmod(0o755)
        git("add", ".")
        git("commit", "-qm", "a")
        git("worktree", "add", "-q", "--detach", str(tree))
        head = git("rev-parse", "HEAD")
        if what == "dirty":
            (tree / "scripts/gate/note").write_text("left over\n")
        if what == "another commit":
            head = "0" * 64
        round_ = subprocess.Popen(["bash", str(HERE / "round.sh"), "r", str(tree), head], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        log = home / "gate/logs/r.log"
        until = time.time() + 30
        while not log.exists() and time.time() < until:
            time.sleep(0.1)
        time.sleep(1.2)
        script = tree / "scripts/gate/full-gate.sh"
        if what == "a foreign compiler":
            subprocess.run(["bash", "-c", f"exec -a {builder} sleep 2"], start_new_session=True)
        elif what == "a renamed checkout":
            repo.rename(home / "renamed")
            time.sleep(1.5)
            (home / "renamed").rename(repo)
        elif what == "a changed gate":
            kept = script.stat()
            script.write_text("y\n")
            time.sleep(1.5)
            script.write_text("x\n")
            os.utime(script, ns=(kept.st_atime_ns, kept.st_mtime_ns))
        elif what == "somebody else's guarded build":
            with (home / "gate/logs/guard.jsonl").open("a") as f:
                f.write(json.dumps({"command": ["cargo", "build"]}) + "\n")
        elif what == "a storage stop":
            (home / "gate/logs/r.storage").write_text("refused\n")
        round_.wait(timeout=60)
        out = home / "gate/rounds/r"
        return json.loads((out / "standing.json").read_text()), (out / "result.txt").read_text()
    finally:
        shutil.rmtree(home, ignore_errors=True)


@unittest.skipUnless(platform.system() == "Darwin", "the rounds run on a Mac: `ps` names processes differently elsewhere")
class Watch(unittest.TestCase):
    def test_each_reason_voids_a_round_and_a_clean_one_stands(self):
        want = {
            "nothing": None,
            "a foreign compiler": "build process(es) that are not this round's",
            "a renamed checkout": "git_link changed during the round",
            "a changed gate": "gate_sha changed during the round",
            "somebody else's guarded build": "guarded build(s) by someone else",
            "a storage stop": "the storage guard ended it",
            "dirty": "the tree was dirty before the round",
            "another commit": "git did not answer with the candidate",
        }
        with ThreadPoolExecutor(len(want)) as pool:
            results = dict(zip(want, pool.map(case, want)))
        low = shutil.disk_usage(pathlib.Path.home()).free <= 20 * 2**30  # Then no round stands, rightly.
        for what, reason in want.items():
            standing, result = results[what]
            # The gate's stand-in fails, and the watcher must not have looked: a result voids nothing.
            self.assertTrue(result.startswith("exit=7 "), f"{what}: {result}")
            why = [w for w in standing["why"] if not (low and "20 GiB" in w)]
            if reason is None:
                self.assertEqual(why, [], what)
                self.assertEqual(standing["steps_seen"], 1)
            else:
                self.assertEqual(standing["standing"], "VOID", what)
                self.assertTrue(any(reason in w for w in why), f"{what}: {why}")


if __name__ == "__main__":
    unittest.main(verbosity=1)
