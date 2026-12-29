#!/usr/bin/env python3
"""Turns the motion acceptance app's log into one JSON report and says whether it passed.

    scion deploy --ios ... --logs 2>&1 | tee run.log ; collect.py run.log --out report.json
    adb logcat -d -v raw -s ScionAccept | collect.py - --out report.json
    collect.py saved-browser-console.txt --out report.json

The exit code is 0 only for a complete run in which nothing failed. A missing scenario is never a
pass, and neither is one that did not run unless --allow-not-run says so.
"""

import argparse
import json
import sys

WORD = "SCION-ACCEPT"
SCENARIOS = range(1, 19)
STATUSES = ("pass", "fail", "not_run")


def parse(lines):
    """The app's JSON objects, in order. Raises ValueError for a line that is cut short."""
    records, pending = [], ""
    for number, line in enumerate(lines, 1):
        at = line.find(WORD)
        if at < 0:
            continue
        rest = line[at + len(WORD):].rstrip("\r\n")
        # A long line arrives as `SCION-ACCEPT+ part` entries closed by a plain `SCION-ACCEPT part`.
        if rest.startswith("+ "):
            pending += rest[2:]
        elif rest.startswith(" "):
            text, pending = pending + rest[1:], ""
            try:
                # Anything after the object belongs to the console that printed it.
                records.append(json.JSONDecoder().raw_decode(text)[0])
            except json.JSONDecodeError as error:
                raise ValueError(f"line {number} is not a whole JSON object: {error}") from error
    if pending:
        raise ValueError("the log ends in the middle of a line")
    return records


def report(records):
    """The last run in `records`, and what is wrong with it as a run."""
    starts = [i for i, r in enumerate(records) if r.get("event") == "start"]
    if not starts:
        return None, ["no start event: the app did not run, or was built without the feature"]
    run = records[starts[-1]:]
    scenarios = [r for r in run if "id" in r]
    done = next((r for r in run if r.get("event") == "done"), None)
    problems = []
    ids = [s["id"] for s in scenarios]
    for wanted in SCENARIOS:
        if ids.count(wanted) != 1:
            problems.append(f"scenario {wanted} reported {ids.count(wanted)} times")
    problems += [f"scenario {s['id']} has unknown status {s.get('status')!r}" for s in scenarios if s.get("status") not in STATUSES]
    problems += [f"scenario {s['id']} passed without a check" for s in scenarios if s.get("status") == "pass" and not s.get("checks")]
    counts = {status: sum(s.get("status") == status for s in scenarios) for status in STATUSES}
    if done is None:
        problems.append("no done event: the run was cut short")
    elif any(done.get(status) != count for status, count in counts.items()):
        problems.append(f"the app counted {done}, the log holds {counts}")
    header = {k: v for k, v in run[0].items() if k != "event"}
    return {**header, "complete": not problems, "summary": counts, "scenarios": scenarios}, problems


def table(result):
    """One row per scenario; a dash is a value the platform, or an older app, does not provide.

    `compared` counts the views checked against the engine: at 0 that check proved nothing.
    """
    def show(value):
        return "-" if value is None else str(value)

    rows = [("id", "scenario", "status", "p50", "p95", "p99", "max ms", "drop", "step us p95", "mem peak MB", "compared")]
    for s in result["scenarios"]:
        perf = s.get("perf") or {}
        interval, memory = perf.get("interval_ms") or {}, perf.get("memory_bytes") or {}
        peak = memory.get("peak")
        rows.append((
            show(s["id"]), s["name"], s["status"], *(show(interval.get(k)) for k in ("p50", "p95", "p99", "max")),
            show(perf.get("dropped")), show((perf.get("step_apply_us") or {}).get("p95")),
            "-" if peak is None else f"{peak / 1048576:.1f}",
            show((s.get("measured") or {}).get("views_compared")),
        ))
    widths = [max(len(row[i]) for row in rows) for i in range(len(rows[0]))]
    return "\n".join("  ".join(cell.ljust(w) for cell, w in zip(row, widths)).rstrip() for row in rows)


def verdict(result, problems, allow_not_run=False):
    """Every reason this run is not a pass."""
    reasons = list(problems)
    for s in result["scenarios"] if result else ():
        status = s.get("status")
        if status == "fail":
            failed = [c["what"] for c in s.get("checks", []) if not c["ok"]]
            reasons.append(f"{s['id']} {s['name']}: {'; '.join(failed)}")
        elif status != "pass" and not (status == "not_run" and allow_not_run):
            reasons.append(f"{s['id']} {s['name']}: {status}, {s.get('reason')}")
    return reasons


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("log", help="log file, or - for stdin")
    parser.add_argument("--out", help="write the report here")
    parser.add_argument("--allow-not-run", action="store_true", help="accept scenarios nothing triggered, such as 12")
    args = parser.parse_args(argv)
    try:
        if args.log == "-":
            records = parse(sys.stdin)
        else:
            with open(args.log, encoding="utf-8", errors="replace") as log:
                records = parse(log)
    except ValueError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    result, problems = report(records)
    if result:
        print(f"{result.get('platform')}, {result.get('device')}, {result.get('build')}")
        print(table(result))
        print(", ".join(f"{count} {status}" for status, count in result["summary"].items()))
        if args.out:
            with open(args.out, "w", encoding="utf-8") as out:
                json.dump(result, out, indent=1, ensure_ascii=False)
                out.write("\n")
    reasons = verdict(result, problems, args.allow_not_run)
    for reason in reasons:
        print(f"not a pass: {reason}", file=sys.stderr)
    return 1 if reasons else 0


if __name__ == "__main__":
    sys.exit(main())
