#!/usr/bin/env python3
"""Overlaps `cargo clippy --all-targets` with `cargo test` in a throwaway workspace and counts the
runs in which a test binary vanished before it could be executed.

    build-lock-collision.py --runs 20 --logs DIR [--scion PATH] [--two-workspaces]

A private CARGO_HOME keeps the fixture out of the machine's artifact store. Without --scion both
commands are raw cargo. With it, both go through `scion build-lock run`.
See docs/BUILD_TOOLCHAIN.md, "Concurrency hazard".
"""
import argparse, json, os, re, shutil, subprocess, sys, tempfile, time
from pathlib import Path

TESTS = 4
DELAYS = [0.0, 0.1, 0.3, 0.6, 1.0]


NESTED = """use std::process::Command;
#[test] fn builds_another_project() {
    let dir = std::env::temp_dir().join(format!("nested-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("Cargo.toml"), "[package]\\nname = \\"nested\\"\\nversion = \\"0.0.0\\"\\n[workspace]\\n").unwrap();
    std::fs::write(dir.join("src/lib.rs"), "").unwrap();
    assert!(Command::new("cargo").arg("build").current_dir(&dir).status().unwrap().success());
    std::fs::remove_dir_all(dir).unwrap();
}
"""


def write_workspace(root, crates, nap, nested, pass_guard):
    root.mkdir(parents=True)
    names = [f"unit{i}" for i in range(crates)]
    (root / "Cargo.toml").write_text(
        '[workspace]\nresolver = "2"\nmembers = [%s]\n' % ", ".join(f'"{n}"' for n in names)
    )
    for n in names:
        (root / n / "src").mkdir(parents=True)
        (root / n / "tests").mkdir()
        (root / n / "Cargo.toml").write_text(
            f'[package]\nname = "{n}"\nversion = "0.0.0"\nedition = "2021"\n'
        )
        (root / n / "src/lib.rs").write_text(
            "pub fn f() -> u8 { 1 }\n#[cfg(test)]\nmod t { #[test] fn u() { assert_eq!(super::f(), 1) } }\n"
        )
        for t in range(TESTS):
            (root / n / f"tests/it{t}.rs").write_text(
                f"#[test] fn i() {{ std::thread::sleep(std::time::Duration::from_millis({nap})); assert_eq!({n}::f(), 1) }}\n"
            )
    # The guard `scion new` writes, and the line that hands it to builds started by tests.
    (root / ".cargo").mkdir()
    (root / ".cargo/config.toml").write_text(
        "[build.gc]\nenabled = false\n" + ('[env]\nCARGO_BUILD_GC_ENABLED = "false"\n' if pass_guard else ""))
    if nested:
        (root / "unit0/tests/it0.rs").write_text(NESTED)


def edit(root, stamp):
    """Changes every crate, so both commands have to compile."""
    for lib in root.glob("*/src/lib.rs"):
        text = re.sub(r"\n// run .*", "", lib.read_text())
        lib.write_text(f"{text.rstrip()}\n// run {stamp}\n")


def age(store, days):
    """Makes the fixture's artifacts look unused for `days`."""
    then = time.time() - days * 86400
    for top, dirs, files in os.walk(store):
        for name in [".", *dirs, *files]:
            os.utime(os.path.join(top, name), (then, then), follow_symlinks=False)


def compilers(base):
    """Compiler processes still working on the fixture."""
    ps = subprocess.run(["ps", "-axo", "command"], capture_output=True, text=True).stdout
    return sum(("rustc" in l or "clippy-driver" in l) and "--crate-name" in l and base in l
               for l in ps.splitlines())


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--runs", type=int, default=20)
    p.add_argument("--logs", type=Path, required=True)
    p.add_argument("--scion", help="scion binary: coordinate through `scion build-lock run`")
    p.add_argument("--cargo", default="cargo")
    p.add_argument("--warm", action="store_true", help="do not edit sources between runs")
    p.add_argument("--two-workspaces", action="store_true", help="run clippy in a second workspace")
    p.add_argument("--crates", type=int, default=6)
    p.add_argument("--pipe-head", action="store_true",
                   help="`clippy 2>&1 | head -1`, then test: the pipe closes under a running cargo")
    p.add_argument("--test-first", action="store_true",
                   help="start clippy after the tests have been built and are executing")
    p.add_argument("--nested-cargo", action="store_true",
                   help="one test builds a project of its own, which has no `build.gc` guard")
    p.add_argument("--idle-days", type=float, default=0,
                   help="age the fixture's artifact root before each run (implies --warm)")
    p.add_argument("--no-clippy", action="store_true",
                   help="run the tests alone; cargo's cleanup keeps a root clippy has built in")
    p.add_argument("--pass-guard", action="store_true",
                   help="hand the guard to nested builds through `[env]`")
    a = p.parse_args()
    a.warm = a.warm or a.idle_days > 0
    a.logs.mkdir(parents=True, exist_ok=True)
    base = Path(tempfile.mkdtemp(prefix="scion-lock-")).resolve()
    first = base / f"scion-fixture-{os.getpid()}-a"
    nap = 300 if a.test_first else 30
    write_workspace(first, a.crates, nap, a.nested_cargo, a.pass_guard)
    second = first
    if a.two_workspaces:
        second = base / f"scion-fixture-{os.getpid()}-b"
        write_workspace(second, a.crates, nap, a.nested_cargo, a.pass_guard)
    os.environ.setdefault("RUSTUP_HOME", str(Path.home() / ".rustup"))
    os.environ["CARGO_HOME"] = str(base / "cargo-home")
    wrap = [a.scion, "build-lock", "run", "--"] if a.scion else []
    clippy = [*wrap, a.cargo, "clippy", "--workspace", "--all-targets", "--no-deps"]
    if a.no_clippy:
        clippy = ["true"]
    test = [*wrap, a.cargo, "test", "--workspace", "--no-fail-fast"]
    print(subprocess.run([a.cargo, "--version"], capture_output=True, text=True).stdout.strip())
    subprocess.run(test, cwd=first, capture_output=True)
    rows = []
    for run in range(a.runs):
        if not a.warm:
            edit(first, run)
            if second != first:
                edit(second, run)
        if a.idle_days:
            # Whatever the previous run lost has to exist again first.
            subprocess.run([a.cargo, "test", "--workspace", "--no-run"], cwd=first, capture_output=True)
            for store in (base / "cargo-home/targets").glob("scion-fixture-*"):
                age(store, a.idle_days)
            # Cargo cleans up at most once a day, and the day has passed too.
            for marker in (base / "cargo-home/targets").glob("*/.cargo-gc-last"):
                marker.unlink()
        logs = [open(a.logs / f"{run:03}-{n}.log", "w") for n in ("clippy", "test")]
        start = time.time()
        orphans = 0
        if a.test_first:
            t = subprocess.Popen(test, cwd=first, stdout=logs[1], stderr=subprocess.STDOUT)
            while t.poll() is None and "Running" not in (a.logs / f"{run:03}-test.log").read_text():
                time.sleep(0.02)
            time.sleep(DELAYS[run % len(DELAYS)])
            # Clippy has something to compile, and the running tests were built without it.
            if not a.warm:
                edit(second, f"{run} clippy")
            c = subprocess.Popen(clippy, cwd=second, stdout=logs[0], stderr=subprocess.STDOUT)
        elif a.pipe_head:
            c = subprocess.Popen(clippy, cwd=second, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
            logs[0].write(c.stdout.readline().decode())
            c.stdout.close()
            c.wait()
            orphans = compilers(str(base))
        else:
            c = subprocess.Popen(clippy, cwd=second, stdout=logs[0], stderr=subprocess.STDOUT)
            time.sleep(DELAYS[run % len(DELAYS)])
        if not a.test_first:
            t = subprocess.Popen(test, cwd=first, stdout=logs[1], stderr=subprocess.STDOUT)
        codes = c.wait(), t.wait()
        for f in logs:
            f.close()
        out = (a.logs / f"{run:03}-test.log").read_text()
        both = out + (a.logs / f"{run:03}-clippy.log").read_text()
        rows.append({
            "run": run, "delay": DELAYS[run % len(DELAYS)], "clippy_exit": codes[0], "test_exit": codes[1],
            "never_executed": out.count("(never executed)"), "enoent": both.count("os error 2"),
            "test_results": len(re.findall(r"^test result:", out, re.M)),
            "compilers_left": orphans, "cargo_lock_wait": both.count("Blocking waiting for file lock"),
            "secs": round(time.time() - start, 2),
        })
        print(json.dumps(rows[-1]), flush=True)
    # A cargo whose pipe was closed is expected to fail; only the test run counts then.
    bad = [r for r in rows if r["test_exit"] or (r["clippy_exit"] and not a.pipe_head)]
    print(json.dumps({
        "managed": bool(a.scion), "clippy": not a.no_clippy, "runs": len(rows), "failed_runs": len(bad),
        "runs_with_never_executed": sum(r["never_executed"] > 0 for r in rows),
        "runs_with_compilers_left": sum(r["compilers_left"] > 0 for r in rows),
        "runs_with_cargo_lock_wait": sum(r["cargo_lock_wait"] > 0 for r in rows),
        "mean_secs": round(sum(r["secs"] for r in rows) / max(1, len(rows)), 2),
    }))
    shutil.rmtree(base, ignore_errors=True)
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
