#!/usr/bin/env python3
"""Merge one benchmark run into a single result line.

    merge_frames.py --on host|emulator|simulator|device <framework> <scenario> <log>... >> results.jsonl

`--on` is what the run script found out about the machine, and it goes into the row: a row must say where it
was measured, or an emulator's numbers are a phone's as soon as someone copies them.

Reads every `SCION_COMPARE {json}` (the app's own report) and `SCION_FRAMES {json}` (the shared
CADisplayLink probe: ios_probe/ScionFrameProbe.swift, ported to Rust in scion-ios) line in the
logs. When a probe line is present, its frame statistics (hz, frames, interval_ms, dropped) replace
the app's own, which are kept as `app_*`, so all three frameworks are measured by one instrument.
Work and memory stay from the app's report. Exits 1 when neither line is found.
"""
import json
import re
import sys

LINE = re.compile(r"(SCION_COMPARE|SCION_FRAMES|SCION_MEM) (\{.*\})")


CLASSES = ("host", "emulator", "simulator", "device")


def main() -> int:
    if len(sys.argv) < 6 or sys.argv[1] != "--on" or sys.argv[2] not in CLASSES:
        print(__doc__, file=sys.stderr)
        return 2
    evidence, framework, scenario, logs = sys.argv[2], sys.argv[3], sys.argv[4], sys.argv[5:]
    found = {}
    for path in logs:
        try:
            text = open(path, errors="replace").read()
        except OSError:
            continue
        for kind, body in LINE.findall(text):
            try:
                found.setdefault(kind, json.loads(body))
            except ValueError:
                pass
    app, probe, mem = found.get("SCION_COMPARE"), found.get("SCION_FRAMES"), found.get("SCION_MEM")
    if app is None and probe is None:
        return 1
    row = dict(app or {})
    row["evidence"], row["framework"], row["scenario"] = evidence, framework, scenario
    if probe is not None:
        for key in ("hz", "frames", "interval_ms", "dropped"):
            if key in row:
                row["app_" + key] = row[key]
            row[key] = probe[key]
        probe_name = probe.get("probe") or "CADisplayLink"
        row["probe"] = f"{probe_name} (shared probe)"
    else:
        row.setdefault("probe", "CADisplayLink (scion telemetry)" if framework == "scion" else "app")
    if mem is not None:
        for key in ("peak_pss_mb", "peak_rss_mb"):
            if key in mem and mem[key] is not None:
                row[key] = mem[key]
    print(json.dumps(row))
    return 0


if __name__ == "__main__":
    sys.exit(main())
