#!/usr/bin/env python3
"""Agentic benchmark: prepare a task for an agent, score what it left, check the checkers.

  bench.py list
  bench.py prepare <task> <run-dir>            scaffold <run-dir>/app, write PROMPT.md and the cargo recorder
  bench.py score <task> <run-dir> [--out F]    judge <run-dir>/app, append one JSON line to F (default <run-dir>/result.json)
  bench.py selftest [task...] [--work DIR]     each reference (and `good` solution) passes, each bad one fails where task.json says

Standard library only. SCION_BIN overrides the `scion` binary (default: target/debug/scion).
"""

import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
TASKS = HERE / "tasks"
SCION = os.environ.get("SCION_BIN", str(REPO / "target/debug/scion"))
# rustc codes for a name, path, method, variant, field or import that does not exist.
UNKNOWN_API = {"E0405", "E0412", "E0422", "E0423", "E0425", "E0432", "E0433", "E0559", "E0560", "E0599", "E0609"}
ANSI = re.compile(r"\x1b\[[0-9;]*m")

# Rules of `scion verify` that are younger than a frozen solution of `selftest`, for the solutions that break them. Nobody may
# change those, so they are held to the rules they were written under. Every other rule counts for them, and for every other
# app, also one that `score` judges, all of them do. Take a line out when tasks are frozen anew.
YOUNGER_RULES = {
    # Blocks since 30 December 2026. "Basil" and "Remove" do not fit in one line at 3.1 times the type, and the row says that it
    # is 104 points high, where two lines do not fit either.
    "plant-shelf/good/recycled-list": {"word_broken"},
}

# The frozen graders import this file from the checkout they grade against. This copy is not the frozen one.
if __name__ != "__main__" and os.environ.get("SCION_BENCH_UNFROZEN") != "1":
    sys.exit(f"{HERE}/bench.py is not the frozen benchmark. Grade with `freeze.py grade -- <options>` (README, Frozen runs);\n"
             "SCION_BENCH_UNFROZEN=1 allows it for work whose grades are not recorded.")

RECORDER = '''#!/usr/bin/env python3
"""Runs the real cargo and appends what happened to cargo.jsonl. Written by bench.py."""
import json, re, subprocess, sys, threading, time
REAL, LOG = {real!r}, {log!r}
start, seen = time.time(), []
child = subprocess.Popen([REAL, *sys.argv[1:]], stdout=subprocess.PIPE, stderr=subprocess.PIPE)
def copy(source, sink):
    for line in iter(source.readline, b""):
        seen.append(line)
        sink.buffer.write(line)
        sink.buffer.flush()
threads = [threading.Thread(target=copy, args=p) for p in ((child.stdout, sys.stdout), (child.stderr, sys.stderr))]
[t.start() for t in threads]
[t.join() for t in threads]
code = child.wait()
text = re.sub(r"(\\x1b|\\\\u001b)\\[[0-9;]*m", "", b"".join(seen).decode("utf-8", "replace"))
with open(LOG, "a") as log:
    log.write(json.dumps({{"args": sys.argv[1:], "exit": code, "secs": round(time.time() - start, 1),
                          "failed_build": "could not compile" in text,
                          "errors": re.findall(r"error\\[(E\\d{{4}})\\]", text)}}) + "\\n")
sys.exit(code)
'''


def run(cmd, cwd, data):
    env = {**os.environ, "SCION_APP_DATA_DIR": str(data)}
    start = time.time()
    done = subprocess.run(cmd, cwd=cwd, env=env, capture_output=True, text=True)
    return done.returncode, done.stdout, ANSI.sub("", done.stderr), round(time.time() - start, 1)


def overlay(source, app):
    if source.is_dir():
        shutil.copytree(source, app, dirs_exist_ok=True)
        # A solution `scion check` must reject is stored as `.rs.txt`, or it would fail this repository's own check.
        for path in source.glob("**/*.rs.txt"):
            stored = app / path.relative_to(source)
            stored.replace(stored.with_suffix(""))


def scaffold(parent):
    subprocess.run([SCION, "new", "app", "--dir", str(parent), "--with-skills"], check=True, capture_output=True)
    return parent / "app"


def prepare(task, run_dir):
    if (run_dir / "app").exists():
        sys.exit(f"{run_dir}/app already exists")
    run_dir.mkdir(parents=True, exist_ok=True)
    overlay(TASKS / task / "starter", scaffold(run_dir))
    shutil.copy(TASKS / task / "PROMPT.md", run_dir / "PROMPT.md")
    recorder = run_dir / "bin/cargo"
    recorder.parent.mkdir(exist_ok=True)
    recorder.write_text(RECORDER.format(real=shutil.which("cargo"), log=str(run_dir / "cargo.jsonl")))
    recorder.chmod(0o755)
    (run_dir / "started").write_text(str(time.time()))
    print(f"prompt: {run_dir}/PROMPT.md\nworking directory: {run_dir}/app\nrun the agent with PATH={run_dir}/bin:{Path(SCION).parent}:$PATH")


def refused_by_younger_rules_alone(out, younger):
    """Whether `scion verify` refused an app for nothing but the kinds in `younger`."""
    try:
        report = json.loads(out)
    except ValueError:
        return False
    blocking = [v["kind"] for v in report["violations"] if v["tier"] == "floor" or (v["tier"] == "reflex" and not v["justified"])]
    seen = len(report["routes"]["observed"]) == len(report["routes"]["requested"])
    rest = seen and all(report[part]["passed"] for part in ("parity", "interaction", "perf"))
    return rest and 0 < len(blocking) == report["total_violations"] and set(blocking) <= set(younger)


def judge(task, app, stop_early=False, younger=()):
    """Runs the gates in order; `failed_at` is the first that failed, or None. `younger`: see [`YOUNGER_RULES`]."""
    accept = (TASKS / task / "accept.rs").read_text()
    # Written last, so an agent's own file of that name cannot stand in for it.
    (app / "tests").mkdir(exist_ok=True)
    (app / "tests/accept.rs").write_text((HERE / "support.rs").read_text() + "\n" + accept)
    gates, failed_at = {}, None
    commands = {
        "build": ["cargo", "test", "--test", "accept", "--no-run"],
        "accept": ["cargo", "test", "--test", "accept"],
        "check": [SCION, "check", "--strict", "--json"],
        "verify": [SCION, "verify", "--summary"],
    }
    try:
        for name, cmd in commands.items():
            if failed_at == "build" or (stop_early and failed_at):
                break
            with tempfile.TemporaryDirectory() as data:
                code, out, err, secs = run(cmd, app, data)
            gate = {"passed": code == 0, "secs": secs}
            if name == "build":
                gate["errors"] = re.findall(r"error\[(E\d{4})\]", err)
            if name == "accept":
                # Every test in accept.rs has to have run: a manifest could switch test targets off.
                ran = sum(int(n) for n in re.findall(r"test result: ok\. (\d+) passed", out))
                gate["passed"] = gate["passed"] and ran == accept.count("#[test]")
            if name == "verify" and not gate["passed"] and refused_by_younger_rules_alone(out, younger):
                gate.update(passed=True, not_counted=sorted(younger))
            if not gate["passed"]:
                failed_at = failed_at or name
                gate["output"] = (out + err)[-3000:]
            gates[name] = gate
    finally:
        (app / "tests/accept.rs").unlink()
    return {"passed": failed_at is None, "failed_at": failed_at, "gates": gates}


def session(run_dir):
    """What the recorder saw while the agent worked."""
    log = run_dir / "cargo.jsonl"
    calls = [json.loads(line) for line in log.read_text().splitlines()] if log.exists() else []
    errors = [code for call in calls for code in call["errors"]]
    return {
        "cargo_calls": len(calls),
        "failed_builds": sum(call["failed_build"] for call in calls),
        "failed_cargo_calls": sum(1 for call in calls if call["exit"] != 0),
        "unknown_api_errors": sum(code in UNKNOWN_API for code in errors),
        "compile_errors": len(errors),
        "cargo_secs": round(sum(call["secs"] for call in calls), 1),
    }


def framework_of(app):
    """The commit of the checkout the app compiles, which need not be this one; `-dirty` if files there differ from it."""
    found = re.search(r'package = "scion-framework", path = "(.*)/crates/scion"', (app / "Cargo.toml").read_text())
    if not found:
        return "unknown"
    git = lambda *args: subprocess.run(["git", "-C", found[1], *args], capture_output=True, text=True).stdout.strip()
    return (git("rev-parse", "HEAD") or "unknown") + ("-dirty" if git("status", "--porcelain") else "")


def score(task, run_dir, out):
    wall = time.time() - float((run_dir / "started").read_text())
    recorded = session(run_dir)
    result = {"task": task, "framework": framework_of(run_dir / "app"), "wall_secs_until_scored": round(wall, 1), "session": recorded, **judge(task, run_dir / "app"),
              "host": {"agent": None, "model": None, "tokens_in": None, "tokens_out": None, "human_interventions": None}}
    with open(out or run_dir / "result.json", "a") as sink:
        sink.write(json.dumps(result) + "\n")
    print(json.dumps(result, indent=2))
    return result["passed"]


def why(output):
    """The assertion or error that failed a gate, to see it is the one the case is about."""
    lines = [line.strip() for line in output.splitlines()]
    for i, line in enumerate(lines):
        if "panicked at" in line:
            return "       " + " ".join(lines[i + 1:i + 4])
    return "       " + next((line for line in lines if "error" in line or '"message"' in line), "no error line")


def selftest(names, work):
    """One scaffold, reset between cases, so its build cache is reused."""
    work.mkdir(parents=True, exist_ok=True)
    app = work / "app" if (work / "app").exists() else scaffold(work)
    pristine = work / "pristine"
    if not pristine.exists():
        shutil.copytree(app, pristine, ignore=shutil.ignore_patterns("target"))
    ok = True
    for task in names:
        root = TASKS / task
        notes = json.loads((root / "task.json").read_text())
        expected = notes["bad"]
        # `good`: a solution unlike the reference that a check once refused by mistake.
        accepted = ["reference", *(f"good/{c}" for c in notes.get("good", []))]
        cases = [*((c, root / c, None) for c in accepted), *((f"bad/{c}", root / "bad" / c, at) for c, at in expected.items())]
        if (root / "starter").is_dir():
            cases.append(("starter", root / "starter", "build"))
        for label, source, want in cases:
            overlay(pristine, app)
            overlay(source, app)
            # copytree keeps old mtimes, and cargo goes by them.
            for path in app.glob("**/*.rs"):
                if "target" not in path.relative_to(app).parts:
                    path.touch()
            got = judge(task, app, stop_early=True, younger=YOUNGER_RULES.get(f"{task}/{label}", ()))
            good = got["failed_at"] == want
            ok &= good
            younger = got["gates"].get("verify", {}).get("not_counted")
            note = f" (refused today, not counted: {', '.join(younger)})" if younger else ""
            print(f"{'ok  ' if good else 'BAD '} {task}/{label}: failed_at={got['failed_at']} expected={want}{note}", flush=True)
            if got["failed_at"]:
                output = got["gates"][got["failed_at"]]["output"]
                print(why(output) if good else output, flush=True)
        # Cargo keeps the app of every case built so far; over all tasks that is several GB.
        subprocess.run([SCION, "storage", "clean", "--build"], cwd=app)
    return ok


def main(args):
    known = sorted(p.name for p in TASKS.iterdir() if p.is_dir())

    def option(name):
        if name in args:
            at = args.index(name)
            value = args[at + 1]
            del args[at:at + 2]
            return Path(value).resolve()
        return None

    out, work = option("--out"), option("--work")
    if args[:1] == ["list"]:
        print("\n".join(known))
        return True
    if args[:1] == ["selftest"]:
        names = args[1:] or known
        if set(names) <= set(known):
            if work:
                return selftest(names, work)
            with tempfile.TemporaryDirectory(prefix="scion-agentic-") as scratch:
                ok = selftest(names, Path(scratch))
                # The build directory can be outside the workspace, where nothing else would delete it.
                subprocess.run(["cargo", "clean"], cwd=Path(scratch) / "app")
                return ok
    elif len(args) == 3 and args[1] in known and args[0] in ("prepare", "score"):
        run_dir = Path(args[2]).resolve()
        if args[0] == "prepare":
            prepare(args[1], run_dir)
            return True
        return score(args[1], run_dir, out)
    sys.exit(f"{__doc__}\ntasks: {', '.join(known)}")


if __name__ == "__main__":
    sys.exit(0 if main(sys.argv[1:]) else 1)
