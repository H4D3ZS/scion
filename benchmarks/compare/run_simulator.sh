#!/usr/bin/env bash
# Scion vs Flutter on the booted iOS Simulator: the same four scenarios as run_device.sh.
#
#   benchmarks/compare/run_simulator.sh [seconds]
#
# Caveat: Flutter supports only debug (JIT) builds on the Simulator, so its numbers here are
# slower than its release numbers on a phone. Scion runs its release build with `devtools`.
# Use run_device.sh for a like-for-like result.
set -euo pipefail

SECONDS_MEASURED=${1:-10}
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
WORK=${TMPDIR:-/tmp}/scion-compare-sim
FLUTTER=${FLUTTER:-flutter}
SCENARIOS=(virtual_list_1000 theme_rebuild hero_morph glass_shader_scroll)
SCION_ID=dev.scion.bench.scion
FLUTTER_ID=dev.scion.bench.flutterBench

xcrun simctl list devices booted | grep -q Booted || { echo "boot a Simulator first"; exit 1; }
rm -rf "$WORK" && mkdir -p "$WORK"

echo "[*] Scion: release + devtools build of scion-gallery (aarch64-apple-ios-sim)"
BIN=$(cd "$ROOT" && cargo build --release --target aarch64-apple-ios-sim -p scion-gallery --bin scion-gallery \
  --features scion-gallery/devtools --message-format=json 2>/dev/null \
  | python3 -I -c 'import sys,json
for l in sys.stdin:
    try: m=json.loads(l)
    except ValueError: continue
    if m.get("reason")=="compiler-artifact" and m.get("executable"): print(m["executable"])' | tail -1)
SCION_APP="$WORK/ScionBench.app"
mkdir -p "$SCION_APP"
cp "$BIN" "$SCION_APP/scion-gallery"
sed -e 's#<string>scion-app</string>#<string>scion-gallery</string>#' -e "s#<string>com.scion.app</string>#<string>$SCION_ID</string>#" \
  "$ROOT/templates/ios-shell.app/Info.plist" > "$SCION_APP/Info.plist"
codesign --force --sign - "$SCION_APP" >/dev/null 2>&1
xcrun simctl install booted "$SCION_APP"

echo "[*] Flutter: debug build of flutter_bench (iphonesimulator; the only Simulator mode)"
(cd "$ROOT/benchmarks/compare/flutter_bench" && "$FLUTTER" build ios --simulator --debug >/dev/null)
xcrun simctl install booted "$ROOT/benchmarks/compare/flutter_bench/build/ios/iphonesimulator/Runner.app"

RESULTS="$WORK/results.jsonl"
: > "$RESULTS"
for framework in ${FRAMEWORKS:-scion flutter}; do
  id=$SCION_ID
  [[ $framework == flutter ]] && id=$FLUTTER_ID
  for scenario in "${SCENARIOS[@]}"; do
    echo "    $framework / $scenario (${SECONDS_MEASURED}s + warm-up)"
    if [[ $framework == flutter ]]; then
      # A Flutter app does not see `SIMCTL_CHILD_*` variables; bake the scenario in.
      (cd "$ROOT/benchmarks/compare/flutter_bench" && "$FLUTTER" build ios --simulator --debug \
        --dart-define=SCION_BENCH=$scenario --dart-define=SCION_BENCH_SECONDS=$SECONDS_MEASURED >/dev/null)
      xcrun simctl install booted "$ROOT/benchmarks/compare/flutter_bench/build/ios/iphonesimulator/Runner.app"
    fi
    log="$WORK/$framework-$scenario.log"
    SIMCTL_CHILD_SCION_BENCH=$scenario SIMCTL_CHILD_SCION_BENCH_REPORT_SECONDS=$SECONDS_MEASURED SIMCTL_CHILD_SCION_PERF_OVERLAY=0 \
      xcrun simctl launch --console --terminate-running-process booted "$id" > "$log" 2>&1 &
    pid=$!
    for _ in $(seq 1 $((SECONDS_MEASURED + 30))); do
      grep -q 'SCION_COMPARE' "$log" 2>/dev/null && break
      sleep 1
    done
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
    xcrun simctl terminate booted "$id" >/dev/null 2>&1 || true
    grep -o 'SCION_COMPARE {.*}' "$log" | head -1 | sed 's/^SCION_COMPARE //' >> "$RESULTS" || echo "      no result (see $log)"
  done
done

python3 -I - "$RESULTS" <<'EOF'
import json, sys
rows = [json.loads(l) for l in open(sys.argv[1]) if l.strip()]
by = {(r["framework"], r["scenario"]): r for r in rows}
print(f'\n{"scenario":22} {"framework":8} {"mode":8} {"hz":>4} {"frames":>6} {"p50":>6} {"p95":>6} {"p99":>6} {"dropped":>7} {"work p99":>8} {"mem MB":>7}')
for scenario in ["virtual_list_1000", "theme_rebuild", "hero_morph", "glass_shader_scroll"]:
    for fw in ["scion", "flutter"]:
        r = by.get((fw, scenario))
        if not r:
            print(f"{scenario:22} {fw:8} (no result)")
            continue
        i, w = r["interval_ms"], r["work_ms"]
        mem = r.get("peak_footprint_mb", r.get("peak_rss_mb", 0))
        print(f'{scenario:22} {fw:8} {r["mode"]:8} {r["hz"]:>4} {r["frames"]:>6} {i["p50"]:>6.2f} {i["p95"]:>6.2f} {i["p99"]:>6.2f} {r["dropped"]:>7} {w["p99"]:>8.2f} {mem:>7.1f}')
EOF
echo "raw results: $RESULTS"
