#!/usr/bin/env python3
"""Print the comparison table from a results.jsonl written through merge_frames.py.

    table.py results.jsonl
"""
import json
import sys

SCENARIOS = ["virtual_list_1000", "theme_rebuild", "hero_morph", "glass_shader_scroll"]
FRAMEWORKS = ["scion", "flutter", "react-native"]


def ms(d, key):
    return f"{d[key]:.2f}" if isinstance(d, dict) and key in d else "-"


rows = [json.loads(line) for line in open(sys.argv[1]) if line.strip()]
classes = {r.get("evidence", "unknown") for r in rows}
if len(classes) != 1 or classes == {"unknown"}:
    sys.exit(f"these rows were measured on {sorted(classes)}: one table is one kind of machine")
evidence = classes.pop()
by = {(r["framework"], r["scenario"]): r for r in rows}
print()
print(f'measured on: {evidence.upper()}' + ("" if evidence == "device" else " (not a phone: these are not device frame times)"))
print(f'{"on":10} {"scenario":22} {"framework":12} {"mode":8} {"hz":>4} {"frames":>6} {"p50":>6} {"p95":>6} {"p99":>6} '
      f'{"p99.9":>6} {"dropped":>7} {"app drop":>8} {"work p99":>8} {"mem MB":>7}')
for scenario in SCENARIOS:
    for fw in FRAMEWORKS:
        r = by.get((fw, scenario))
        if not r:
            continue
        i = r.get("interval_ms", {})
        mem = r.get("peak_pss_mb", r.get("peak_footprint_mb", r.get("peak_rss_mb")))
        print(f'{evidence:10} {scenario:22} {fw:12} {str(r.get("mode", "-")):8} {r.get("hz", 0):>4} {r.get("frames", 0):>6} '
              f'{ms(i, "p50"):>6} {ms(i, "p95"):>6} {ms(i, "p99"):>6} {ms(i, "p999"):>6} {r.get("dropped", 0):>7} '
              f'{str(r.get("app_dropped", "-")):>8} {ms(r.get("work_ms"), "p99"):>8} '
              f'{(f"{mem:.1f}" if mem is not None else "-"):>7}')
probes = sorted({str(r.get("probe", "")) for r in rows if r.get("probe")})
probe_label = ", ".join(probes) if probes else "shared display probe"
print(f"\nframe intervals in ms from the same main-thread probe in every app ({probe_label});")
print("dropped = interval > 1.15x budget.")
print("app drop = the app's own count (Scion telemetry, Flutter FrameTiming, React Native JS-thread rAF).")
print("work = Scion Rust state+layout+mount / Flutter build+raster / RN JS rAF per frame;")
print("memory = Android TOTAL PSS (dumpsys meminfo) / iOS Scion phys_footprint / Flutter RSS (peak); '-' = not reported.")
