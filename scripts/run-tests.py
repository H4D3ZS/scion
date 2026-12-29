#!/usr/bin/env python3
"""Runs `cargo test` and fails when fewer tests ran than expected.

`cargo test` exits 0 when a filter, a missing feature or a `cfg` leaves nothing to run. This passes the
output through whole, then prints one JSON line with what was discovered, executed and ignored.

A test that fails is also appended to target/test-failures.jsonl with its message, the commit, the load
and the free space, and no later run removes it: a failure that does not come back when the tests are
run again is a defect that is still there, and this is then all there is to go on.

    scripts/run-tests.py --min 10 -- -p motion-acceptance --features acceptance

These are unit and integration tests on the host. They say nothing about a device, simulator or
browser: for that see docs/MOTION_ACCEPTANCE.md.
"""
import argparse
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import time

RUNNING = re.compile(r"^running (\d+) tests?$")
RESULT = re.compile(r"^test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored; \d+ measured; (\d+) filtered out")
FAILED = re.compile(r"^test (.+?) \.\.\. .*FAILED$")
REPORT = re.compile(r"^---- (.+?) stdout ----$")
IGNORED = re.compile(r"^test (.+?) \.\.\. ignored(?:, (.*))?$")


def summarize(lines):
    """Counts from the output of the test harness."""
    counts = {"discovered": 0, "executed": 0, "passed": 0, "failed": 0, "ignored": 0, "filtered_out": 0}
    started = finished = 0
    ignored = []
    for line in lines:
        line = line.rstrip("\n")
        if match := RUNNING.match(line):
            started += 1
            counts["discovered"] += int(match[1])
        elif match := RESULT.match(line):
            finished += 1
            for name, value in zip(("passed", "failed", "ignored", "filtered_out"), match.groups()):
                counts[name] += int(value)
        elif match := IGNORED.match(line):
            ignored.append({"test": match[1], "reason": match[2] or "none given"})
    counts["discovered"] += counts["filtered_out"]
    counts["executed"] = counts["passed"] + counts["failed"]
    return {**counts, "binaries": started, "unfinished_binaries": started - finished, "ignored_tests": ignored}


def failed_tests(lines):
    """Each test that failed, with the start of what it printed. One name can fail in two binaries."""
    names, said, current = [], {}, None
    for line in (line.rstrip("\n") for line in lines):
        if match := FAILED.match(line):
            names.append(match[1])
        elif match := REPORT.match(line):
            current = said.setdefault(match[1], [])
        elif line == "failures:" or RESULT.match(line):
            current = None
        elif current is not None and line:
            current.append(line)
    return [{"test": name, "output": "\n".join(said.get(name, []))[:4000]} for name in names]


def machine():
    """What a failure that depends on the machine depends on."""
    load = [round(value, 1) for value in os.getloadavg()] if hasattr(os, "getloadavg") else None
    return {"load_average": load, "free_gib": round(shutil.disk_usage(".").free / 2**30, 1)}


def record(path, failed, context):
    """Appends to `path`, which says of a failure what a second run would not."""
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("a") as log:
        for failure in failed:
            log.write(json.dumps({**context, **failure}) + "\n")


def problems(summary, minimum):
    """Why a run that cargo calls a success is not one."""
    found = []
    if summary["executed"] < minimum:
        found.append(f"{summary['executed']} tests ran, expected at least {minimum}")
    if summary["unfinished_binaries"]:
        found.append(f"{summary['unfinished_binaries']} test binaries printed no result")
    return found


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--min", type=int, default=1, help="fewest tests that must run (default 1)")
    parser.add_argument("cargo_args", nargs="+", help="arguments for `cargo test`, after --")
    args = parser.parse_args()

    before = machine()
    lines = []
    process = subprocess.Popen(
        ["cargo", "test", *args.cargo_args], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace"
    )
    for line in process.stdout:
        sys.stdout.write(line)
        lines.append(line)
    code = process.wait()
    summary = summarize(lines)
    failures = problems(summary, args.min)
    after, failed = machine(), failed_tests(lines)
    if failed:
        commit = subprocess.run(["git", "rev-parse", "HEAD"], capture_output=True, text=True).stdout.strip()
        log = pathlib.Path(__file__).resolve().parents[1] / "target" / "test-failures.jsonl"
        context = {"time": time.strftime("%Y-%m-%dT%H:%M:%S%z"), "commit": commit, "cargo_args": args.cargo_args,
                   "cargo_exit": code, "before": before, "after": after}
        record(log, failed, context)
        print(f"run-tests: {len(failed)} failed under load {before['load_average']} to {after['load_average']}; "
              f"recorded in {log}. If they pass when run again, they are not fixed.")
    print("run-tests:", json.dumps({"cargo_exit": code, "minimum": args.min, **summary, "failed_tests": [f["test"] for f in failed],
                                    "before": before, "after": after, "problems": failures}))
    return code or int(bool(failures))


if __name__ == "__main__":
    sys.exit(main())
