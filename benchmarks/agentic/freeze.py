#!/usr/bin/env python3
"""Proves that a frozen benchmark is graded against the frozen framework, or refuses. No model takes part and nothing is compiled.

  freeze.py grade [--framework DIR] [--work DIR] [--bench B] -- <options of grade.py>   set up, check, grade, check again
  freeze.py check [--framework DIR] [--bench B] [--json F]     only check; without --framework, the environment as it is
  freeze.py manifest [DIR]                                     compare DIR/benchmarks/agentic with the frozen files

A graded app reaches the framework by two paths, and both are followed here with the real binary and the real Cargo:
`scion new` writes one into the app, and `scion verify` writes another into its harness: the checkout the binary was built in,
whatever SCION_SRC says. `grade` redirects the second with a `cargo` that corrects the harness before it is built. It starts
the grader itself, because a script in between could set PATH or TMPDIR again after the check (a6-grade.sh does).
Exit 0: every path ends in the frozen commit. Exit 1: refused. What is pinned is in freeze/record.json."""

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
PINS = HERE / "freeze"
RECORD = json.loads((PINS / "record.json").read_text())
MARK = "# Written by benchmarks/agentic/freeze.py"
SHIM = """#!/bin/bash
{mark}: the harness of `scion verify` gets the frozen scion-cli, not the checkout the binary was built in.
prev=; for a in "$@"; do [ "$prev" = --manifest-path ] && manifest=$a; prev=$a; done
case "${{manifest:-}}" in
  */cache/verify/*/Cargo.toml) /usr/bin/sed -i '' 's#^scion-cli = .*#scion-cli = {{ path = "{framework}/crates/scion-cli" }}#' "$manifest" || exit 1;;
esac
exec "${{SCION_FREEZE_PROBE:-{real}}}" "$@"
"""
# Stands in for Cargo while `scion verify` is asked where it would build from: keeps the harness, builds nothing.
PROBE = """#!/bin/bash
prev=; for a in "$@"; do [ "$prev" = --manifest-path ] && manifest=$a; prev=$a; done
if [ "$1" = run ]; then cp "$manifest" "{out}"; exit 1; fi
exec "{real}" "$@"
"""
# Any of these changes what the compiler does without changing a file.
REFUSED_ENV = re.compile(r"^(RUSTFLAGS|RUSTC|RUSTC_WRAPPER|RUSTC_WORKSPACE_WRAPPER|RUSTUP_TOOLCHAIN|CARGO_ENCODED_RUSTFLAGS|CARGO_TARGET_DIR|"
                         r"CARGO_BUILD_(RUSTC.*|RUSTFLAGS|TARGET|TARGET_DIR)|CARGO_PROFILE_.*|CARGO_TARGET_.*_RUSTFLAGS)$")


def sha(path):
    with open(path, "rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def text_of(cmd, **more):
    done = subprocess.run([str(c) for c in cmd], capture_output=True, text=True, **more)
    return done.returncode, done.stdout, done.stderr.strip()


def manifest_faults(root):
    """Files of benchmarks/agentic that differ from the frozen ones, are missing, or were added."""
    want = dict(reversed(line.split("  ", 1)) for line in (PINS / "MANIFEST.sha256").read_text().splitlines())
    base = root / "benchmarks/agentic"
    have = {str(p.relative_to(root)): sha(p) for p in base.rglob("*") if p.is_file() and "__pycache__" not in p.parts}
    return sorted(f"{'changed' if n in have and n in want else 'missing' if n in want else 'added'}: {n}"
                  for n in want.keys() | have.keys() if want.get(n) != have.get(n))


def checkout_faults(root):
    """Why the checkout at `root` is not the frozen commit."""
    code, head, err = text_of(["git", "-C", root, "rev-parse", "HEAD"])
    if code:
        return [f"{root}: {err}"]
    faults = [] if head.strip() == RECORD["commit"] else [f"{root} is at {head[:12]}, not {RECORD['commit'][:12]}"]
    dirty = text_of(["git", "-C", root, "status", "--porcelain"])[1].splitlines()
    return faults + ([f"{root} has {len(dirty)} uncommitted change(s), first: {dirty[0].strip()}"] if dirty else [])


def local_packages(project):
    """Where Cargo takes every package that is not from the registry, resolved with exactly the pinned versions."""
    code, out, err = text_of(["cargo", "metadata", "--locked", "--offline", "--format-version", "1", "--filter-platform", RECORD["host"]], cwd=project)
    if code:
        raise ValueError(" ".join(err.split())[:400])
    return [Path(p["manifest_path"]).parent.resolve() for p in json.loads(out)["packages"] if p["source"] is None]


def scaffold(scion, parent, env=None):
    code, _, err = text_of([scion, "new", "app", "--dir", parent, "--with-skills"], env=env)
    if code:
        raise ValueError(f"scion new: {err[:300]}")
    return parent / "app"


def app_framework(app):
    return re.findall(r'package = "scion-framework", path = "(.*)/crates/scion"', (app / "Cargo.toml").read_text())


def verify_harness(scion, app, scratch):
    """The Cargo.toml `scion verify` would build for `app`. HOME is a scratch one, so no shared harness is touched."""
    kept, stub, home = scratch / "harness.toml", scratch / "stub/cargo", Path.home()
    stub.parent.mkdir()
    first = shutil.which("cargo")
    shimmed = MARK in Path(first).read_bytes()[:400].decode("utf-8", "replace")
    stub.write_text(PROBE.format(out=kept, real=RECORD["cargo"]["path"].replace("~", str(home))))
    stub.chmod(0o755)
    env = {**os.environ, "HOME": str(scratch), "CARGO_HOME": os.environ.get("CARGO_HOME", str(home / ".cargo")), "RUSTUP_HOME": os.environ.get("RUSTUP_HOME", str(home / ".rustup"))}
    env |= {"SCION_FREEZE_PROBE": str(stub)} if shimmed else {"PATH": f"{stub.parent}:{os.environ['PATH']}"}
    _, out, err = text_of([scion, "verify", "--summary"], cwd=app, env=env)
    if not kept.exists():
        raise ValueError(f"scion verify built no harness: {(err or out)[:300]}")
    return kept.read_text()


def audit(bench):
    """Every pin, judged in the environment a grader started now would get: name -> list of faults."""
    pins, home = {}, str(Path.home())
    scion = os.environ.get("SCION_BIN", "")
    repo = Path(os.environ.get("SCION_REPO", RECORD["default_repo"].replace("~", home))).resolve()
    work = Path(tempfile.gettempdir()) / "scion-local-bench-work"

    pins["checkout the grader uses"] = checkout_faults(repo)
    pins["tasks and grading code"] = manifest_faults(repo)

    want = RECORD["benches"][bench]
    have = sha(scion) if scion and Path(scion).is_file() else None
    pins["scion binary"] = [] if have == want["scion"] else [f"SCION_BIN ({scion or 'not set'}) is not the frozen binary of {bench}"]
    root = Path(want["root"].replace("~", home))
    if sha(root / want["frozen"]) != want["frozen_sha256"]:
        pins["prompts, packs and unseen tasks"] = [f"{want['frozen']} itself changed"]
    else:
        files = json.loads((root / want["frozen"]).read_text())["files"]
        pins["prompts, packs and unseen tasks"] = [f"changed or missing: {n}" for n, h in files.items() if n != "binary" and (not (root / n).is_file() or sha(root / n) != h)]

    tool = []
    if text_of(["rustc", "-vV"])[1].strip() != RECORD["rustc"]:
        tool.append("rustc is another version")
    for name in ("cargo", "cargo_config"):
        path = Path(RECORD[name]["path"].replace("~", home))
        if not path.is_file() or sha(path) != RECORD[name]["sha256"]:
            tool.append(f"{path} is not the recorded one")
    if os.environ.get("CARGO_FORK_AUTO_UPDATE") != "0":
        tool.append("CARGO_FORK_AUTO_UPDATE is not 0: the Cargo fork may replace itself during the run")
    pins["toolchain"] = tool + [f"{k} is set" for k in sorted(os.environ) if REFUSED_ENV.match(k)]

    # Where the framework really comes from. SCION_REPO says nothing about it.
    app_faults, verify_faults = [], []
    pins["framework the app compiles"], pins["framework `scion verify` compiles"] = app_faults, verify_faults
    if have:
        with tempfile.TemporaryDirectory(prefix="scion-freeze-") as tmp:
            tmp = Path(tmp).resolve()
            try:
                app = scaffold(scion, tmp)
                shutil.copy(PINS / "app.Cargo.lock", app / "Cargo.lock")
                app_faults += foreign(local_packages(app), app)
                harness = tmp / "harness"
                (harness / "src").mkdir(parents=True)
                (harness / "src/main.rs").write_text("fn main() {}\n")
                (harness / "Cargo.toml").write_text(verify_harness(scion, app, tmp))
                shutil.copy(PINS / "verify.Cargo.lock", harness / "Cargo.lock")
                verify_faults += [f"the harness names {path}" for path in re.findall(r'^scion-cli = \{ path = "(.*)/crates/scion-cli"', (harness / "Cargo.toml").read_text(), re.M)
                                  if checkout_faults(Path(path))]
                verify_faults += foreign(local_packages(harness), app, harness)
            except (OSError, ValueError) as e:
                (verify_faults if (tmp / "harness").exists() else app_faults).append(str(e))
    else:
        app_faults.append("not checked: no scion binary")
    if have and app_faults and not verify_faults:
        verify_faults.append("not proven: the app itself does not resolve")

    # The graders use an app again if it is there, and then never ask `scion new`.
    cached = []
    for name in ("app", "pristine"):
        if not (work / name / "Cargo.toml").is_file():
            cached.append(f"{work / name} does not exist: a new one would resolve its own dependency versions")
            continue
        found = app_framework(work / name)
        cached += [f"{work / name} compiles {path}" for path in found if checkout_faults(Path(path))] or ([] if found else [f"{work / name} names no framework"])
        if not (work / name / "Cargo.lock").is_file() or sha(work / name / "Cargo.lock") != sha(PINS / "app.Cargo.lock"):
            cached.append(f"{work / name}/Cargo.lock is not the pinned one")
    lock = work / "app/target/scion-verify/Cargo.lock"
    if not lock.is_file() or sha(lock) != sha(PINS / "verify.Cargo.lock"):
        cached.append(f"{lock} is not the pinned one")
    pins["cached app and dependency versions"] = cached
    return pins


def foreign(packages, *own):
    """Faults of the checkouts these packages come from, apart from the app's own crates."""
    roots = {p.parents[1] for p in packages if not any(p.is_relative_to(o) for o in own)}
    return [fault for root in sorted(roots) for fault in checkout_faults(root)] or ([] if roots else ["no framework package was resolved"])


def enter(framework, work, bench):
    """The environment in which every path should end in `framework`. Changes os.environ; what it does is then checked, not assumed."""
    framework, home = framework.resolve(), str(Path.home())
    (work / "bin").mkdir(parents=True, exist_ok=True)
    real = shutil.which("cargo")
    if MARK in Path(real).read_bytes()[:400].decode("utf-8", "replace"):
        sys.exit("already inside `freeze.py grade`")
    (work / "bin/cargo").write_text(SHIM.format(mark=MARK, framework=framework, real=real))
    (work / "bin/cargo").chmod(0o755)
    for name in [k for k in os.environ if REFUSED_ENV.match(k)]:
        del os.environ[name]
    os.environ |= {"SCION_REPO": str(framework), "SCION_SRC": str(framework), "TMPDIR": str(work), "PATH": f"{work / 'bin'}:{os.environ['PATH']}",
                   "SCION_BIN": RECORD["benches"][bench]["binary"].replace("~", home), "CARGO_FORK_AUTO_UPDATE": "0", "PYTHONDONTWRITEBYTECODE": "1"}
    tempfile.tempdir = None
    shop = work / "scion-local-bench-work"
    if not shop.exists():
        shop.mkdir()
        app = scaffold(os.environ["SCION_BIN"], shop)
        shutil.copy(PINS / "app.Cargo.lock", app / "Cargo.lock")
        shutil.copytree(app, shop / "pristine")
        (app / "target/scion-verify").mkdir(parents=True)
        shutil.copy(PINS / "verify.Cargo.lock", app / "target/scion-verify/Cargo.lock")


def report(pins, out=None):
    for name, faults in pins.items():
        print(f"{'FAIL' if faults else 'ok  '} {name}")
        for fault in faults[:4]:
            print(f"       {fault}")
        if len(faults) > 4:
            print(f"       and {len(faults) - 4} more")
    passed = not any(pins.values())
    print(f"{'PASS' if passed else 'REFUSED'}: {'every path ends in' if passed else 'this would not be graded against'} {RECORD['commit'][:12]}", flush=True)
    if out:
        out.write_text(json.dumps({"passed": passed, "commit": RECORD["commit"], "faults": pins}, indent=1) + "\n")
    return passed


def guarded(command, bench, cwd=None, out=None):
    """Runs `command` between two checks. The second one catches what changed while it ran."""
    if not report(audit(bench), out):
        return False
    code = subprocess.run(command, cwd=cwd).returncode
    print("after the run:")
    if not report(audit(bench), out):
        print("discard the grades of this run")
        return False
    return code == 0


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("do", choices=("grade", "check", "manifest"))
    parser.add_argument("dir", nargs="?", type=Path)
    parser.add_argument("--framework", type=Path)
    parser.add_argument("--work", type=Path, default=Path.home() / ".scion-swarm/scratch/agentic-freeze")
    parser.add_argument("--bench", choices=RECORD["benches"], default="bench-07")
    parser.add_argument("--json", type=Path)
    at = sys.argv.index("--") if "--" in sys.argv else len(sys.argv)
    args, options = parser.parse_args(sys.argv[1:at]), sys.argv[at + 1:]
    frozen = Path(RECORD["worktree"].replace("~", str(Path.home())))
    if args.do == "manifest":
        faults = manifest_faults((args.dir or frozen).resolve())
        print("\n".join(faults) or "every file is the frozen one")
        return not faults
    if args.do == "check":
        if not args.framework:
            return report(audit(args.bench), args.json)
        with tempfile.TemporaryDirectory(prefix="scion-freeze-work-") as work:
            enter(args.framework, Path(work).resolve(), args.bench)
            return report(audit(args.bench), args.json)
    if not options:
        parser.error("give the options of grade.py after --")
    if any(o.startswith("--w") for o in options):
        parser.error("give --work before --: the grader has to use the app that is checked")
    root = Path(RECORD["benches"][args.bench]["root"].replace("~", str(Path.home())))
    # grade.py keeps a receipt of its self-test, but it names only the items and the binary: one from another framework would do.
    proof = args.work.resolve() / f"selftest-{args.bench}.json"
    pins = {"commit": RECORD["commit"], "scion": RECORD["benches"][args.bench]["scion"]}
    if "--cargo" in options and not (proof.is_file() and json.loads(proof.read_text()) == pins):
        sys.exit("the graders have not been tested against the frozen framework: run `freeze.py grade -- --selftest-cargo` first")
    enter(args.framework or frozen, args.work.resolve(), args.bench)
    passed = guarded([sys.executable, "-B", "grade.py", *options], args.bench, root, args.json)
    if passed and "--selftest-cargo" in options:
        proof.write_text(json.dumps(pins) + "\n")
    return passed


if __name__ == "__main__":
    sys.exit(0 if main() else 1)
