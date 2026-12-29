#!/usr/bin/env python3
"""Turns raw `runs.jsonl` files into markdown. Every run is in the table: nothing is dropped, a
failed step is listed, and a session with any contaminated run is refused as a whole."""

from __future__ import annotations

import argparse
import json
import statistics
import sys
from pathlib import Path

SCHEMA = 1
VALIDATION = "contaminated-validation-only"
STATUSES = ("ok", "failed", "skipped")
RUN_KEYS = {"seq": int, "scenario": str, "project": str, "target": str, "step": str, "rep": int, "status": str, "contaminated": bool}


class SchemaError(ValueError):
    """A results file this version cannot read."""


def load(lines):
    """(session, runs, completed) from the lines of one runs.jsonl."""
    session, runs, completed = None, [], False
    for n, line in enumerate(lines, 1):
        if not line.strip():
            continue
        try:
            rec = json.loads(line)
        except ValueError:
            raise SchemaError("line %d is not JSON" % n)
        kind = rec.get("type")
        if kind == "session":
            if session is not None:
                raise SchemaError("line %d: second session in one file" % n)
            if rec.get("schema") != SCHEMA:
                raise SchemaError("schema %r, expected %d" % (rec.get("schema"), SCHEMA))
            for key in ("label", "environment", "source"):
                if key not in rec:
                    raise SchemaError("session record lacks %r" % key)
            session = rec
        elif kind == "run":
            for key, want in RUN_KEYS.items():
                if not isinstance(rec.get(key), want):
                    raise SchemaError("line %d: %r is missing or not %s" % (n, key, want.__name__))
            if rec["status"] not in STATUSES:
                raise SchemaError("line %d: unknown status %r" % (n, rec["status"]))
            runs.append(rec)
        elif kind == "end":
            completed = bool(rec.get("completed"))
        else:
            raise SchemaError("line %d: unknown record type %r" % (n, kind))
    if session is None:
        raise SchemaError("no session record")
    if [r["seq"] for r in runs] != list(range(1, len(runs) + 1)):
        raise SchemaError("run numbers have gaps: records were removed or reordered")
    return session, runs, completed


def is_contaminated(session, runs):
    return session["label"] == VALIDATION or any(r["contaminated"] for r in runs)


def spread(values):
    """median, min, max and (max - min) / median, the last as a percentage."""
    mid = statistics.median(values)
    return mid, min(values), max(values), (100 * (max(values) - min(values)) / mid if mid else 0.0)


def mib(n):
    return "%.1f" % (n / (1 << 20))


def table(head, rows):
    return ["| " + " | ".join(head) + " |", "|" + "---|" * len(head)] + ["| " + " | ".join(r) + " |" for r in rows] + [""]


def groups(runs):
    """Runs by (scenario, project, target, step), in the order they first appear."""
    out = {}
    for r in runs:
        out.setdefault((r["scenario"], r["project"], r["target"], r["step"]), []).append(r)
    return out


def render(session, runs, completed):
    env, src = session["environment"], session["source"]
    md = []
    if is_contaminated(session, runs):
        md += ["> **%s** — this session ran on a busy machine or as a validation pass. Its numbers show that the harness works; "
               "do not quote them." % VALIDATION, ""]
    if not completed:
        md += ["> The session ended early; later scenarios are missing.", ""]
    md += ["- cargo: `%s`" % env["cargo"]["line"], "- rustc: `%s`" % (env["rustc"].splitlines() or ["?"])[0],
           "- host: %s, %s CPUs, %s, %s GiB RAM" % (env["host"]["cpu"], env["host"]["cpus"], env["host"]["os"],
                                                   round((env["memory"].get("total_bytes") or 0) / (1 << 30))),
           "- build jobs: %s; load average at start: %s; free disk: %d GiB" % (
               env["jobs"], " ".join("%.2f" % x for x in env["load_average"]), env["free_disk_bytes"] >> 30),
           "- source: `%s`%s; started %s" % (src["head"][:12], " (dirty)" if src["dirty"] else "", session.get("started", "?")), ""]
    timed, sizes, problems, settles = [], [], [], 0
    for (scenario, project, target, step), rs in groups(runs).items():
        problems += ["%s %s/%s %s #%d: %s — %s" % (scenario, project, target, r["step"], r["rep"], r["status"],
                                                 (r.get("reason") or "exit %s" % r.get("exit")).strip().replace("\n", " ")[:300])
                     for r in rs if r["status"] != "ok"]
        ok = [r for r in rs if r["status"] == "ok"]
        if step == "settle":
            settles += len(ok)
            continue
        sizes += [r for r in ok if "sections" in r]
        values = [r["latency_s"] if "latency_s" in r else r["wall_s"] for r in ok if "latency_s" in r or "wall_s" in r]
        if not values:
            continue
        mid, low, high, pct = spread(values)
        med = lambda key: [r[key] for r in ok if key in r]  # noqa: E731
        rss, growth = med("peak_tree_rss_bytes"), [r["storage_growth_bytes"]["total"] for r in ok if "storage_growth_bytes" in r]
        fresh, rebuilt = med("fresh_units"), med("rebuilt_units")
        timed.append([scenario, project, target, step, "%d/%d" % (len(ok), len(rs)), "%.2f" % mid, "%.2f–%.2f" % (low, high), "%.0f%%" % pct,
                      mib(max(rss)) if rss else "—", mib(statistics.median(growth)) if growth else "—",
                      "%d / %d" % (statistics.median(fresh), statistics.median(rebuilt)) if fresh else "—"])
    if timed:
        md += ["### Time, memory, storage, reuse", ""]
        md += table(["Scenario", "Project", "Target", "Step", "ok / runs", "Median s", "Min–max s", "Spread", "Peak tree RSS MiB (max)",
                     "Storage growth MiB (median)", "Units fresh / rebuilt (median)"], timed)
        md += ["Spread is (max − min) / median over every successful run; no run is dropped as an outlier.", ""]
    segments = sorted({(r["scenario"], r["step"], r["segment"]) for r in runs if "segment" in r})
    md += ["- `%s` %s measures: %s." % s for s in segments] + ([""] if segments else [])
    pairs = {}
    for r in runs:
        if r["scenario"] == "lock" and r["status"] == "ok" and r["step"].startswith("noop-"):
            pairs.setdefault(r["rep"], {})[r["step"]] = r["wall_s"]
    diffs = [p["noop-locked"] - p["noop-direct"] for p in pairs.values() if len(p) == 2]
    if diffs:
        mid, low, high, _ = spread(diffs)
        md += ["Lock overhead per no-op build (paired difference, %d pairs): median %+.0f ms, range %+.0f to %+.0f ms." % (
            len(diffs), 1000 * mid, 1000 * low, 1000 * high), ""]
    for r in sizes:
        md += ["### Release size: %s (`%s`, %s)" % (r["target"], r["artifact"], r["format"]), "",
               "%s bytes on disk, %s bytes at zlib level 9." % (format(r["file_bytes"], ","), format(r["zlib9_bytes"], ",")), ""]
        rows = sorted(r["sections"].items(), key=lambda kv: -kv[1])
        md += table(["Section", "Bytes", "Share"], [["`%s`" % k, format(v, ","), "%.1f%%" % (100 * v / r["file_bytes"])] for k, v in rows])
    if settles:
        md += ["%d unreported `settle` builds returned the tree to its baseline between edits; they are in the raw file." % settles, ""]
    if problems:
        md += ["### Failed or skipped", ""] + ["- " + p for p in problems] + [""]
    return "\n".join(md)


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("runs", type=Path, nargs="+", help="runs.jsonl files; each session gets its own tables and none are pooled")
    p.add_argument("--include-contaminated", action="store_true", help="also render sessions labelled " + VALIDATION)
    args = p.parse_args(argv)
    code = 0
    for path in args.runs:
        try:
            session, runs, completed = load(path.read_text().splitlines())
        except (OSError, SchemaError) as e:
            print("%s: %s" % (path, e), file=sys.stderr)
            return 1
        if is_contaminated(session, runs) and not args.include_contaminated:
            print("%s: %s; not summarised (--include-contaminated shows it with a banner)" % (path, VALIDATION), file=sys.stderr)
            code = 2
            continue
        print(render(session, runs, completed))
    return code


if __name__ == "__main__":
    sys.exit(main())
