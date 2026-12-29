#!/usr/bin/env bash
# Scion vs Flutter vs React Native on the booted iOS Simulator: the same four scenarios as
# run_device.sh. Frame statistics come from the same main-run-loop CADisplayLink probe in every
# app (ios_probe/ScionFrameProbe.swift in Flutter and React Native, its Rust port in scion-ios).
#
#   [FRAMEWORKS="scion flutter react-native"] benchmarks/compare/run_simulator.sh [seconds]
#
# Caveat: Flutter supports only debug (JIT) builds on the Simulator, so its numbers here are
# slower than its release numbers on a phone. Scion runs its release build with `devtools`,
# React Native its release build (build it first, see README). Use run_device.sh for a
# like-for-like result.
set -euo pipefail

SECONDS_MEASURED=${1:-10}
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
TOOLS="$ROOT/benchmarks/compare/tools"
FRAMEWORKS=${FRAMEWORKS:-scion flutter react-native}
WORK=${TMPDIR:-/tmp}/scion-compare-sim
FLUTTER=${FLUTTER:-flutter}
read -r -a SCENARIOS <<< "${SCENARIOS:-virtual_list_1000 theme_rebuild hero_morph glass_shader_scroll}"
SCION_ID=dev.scion.bench.scion
FLUTTER_ID=dev.scion.bench.flutterBench

xcrun simctl list devices booted | grep -q Booted || { echo "boot a Simulator first"; exit 1; }
rm -rf "$WORK" && mkdir -p "$WORK"

if [[ " $FRAMEWORKS " == *" scion "* ]]; then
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
fi

if [[ " $FRAMEWORKS " == *" flutter "* ]]; then
echo "[*] Flutter: debug build of flutter_bench (iphonesimulator; the only Simulator mode)"
(cd "$ROOT/benchmarks/compare/flutter_bench" && "$FLUTTER" build ios --simulator --debug >/dev/null)
xcrun simctl install booted "$ROOT/benchmarks/compare/flutter_bench/build/ios/iphonesimulator/Runner.app"
fi

RESULTS="$WORK/results.jsonl"
: > "$RESULTS"
missing=0  # Scenarios without a result. The table is still printed, and the run still fails.
for framework in $FRAMEWORKS; do
  if [[ $framework == react-native ]]; then
    RESULTS="$RESULTS" SCENARIOS="${SCENARIOS[*]}" "$TOOLS/rn_simulator.sh" "$SECONDS_MEASURED" || missing=$((missing + 1))
    continue
  fi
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
    # The env reaches Scion and the native probe; the launch arguments reach the probe through
    # UserDefaults either way (Flutter's Dart side gets the scenario from the --dart-define above).
    SIMCTL_CHILD_SCION_BENCH=$scenario SIMCTL_CHILD_SCION_BENCH_REPORT_SECONDS=$SECONDS_MEASURED SIMCTL_CHILD_SCION_PERF_OVERLAY=0 \
      xcrun simctl launch --console --terminate-running-process booted "$id" \
      -SCION_BENCH "$scenario" -SCION_BENCH_SECONDS "$SECONDS_MEASURED" > "$log" 2>&1 &
    pid=$!
    for _ in $(seq 1 $((SECONDS_MEASURED + 30))); do
      grep -q 'SCION_COMPARE' "$log" 2>/dev/null && grep -q 'SCION_FRAMES' "$log" && break
      sleep 1
    done
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
    xcrun simctl terminate booted "$id" >/dev/null 2>&1 || true
    python3 -I "$TOOLS/merge_frames.py" --on simulator "$framework" "$scenario" "$log" >> "$RESULTS" || { echo "      no result (see $log)"; missing=$((missing + 1)); }
  done
done

python3 -I "$TOOLS/table.py" "$RESULTS"
echo "raw results: $RESULTS"
[[ $missing == 0 ]] || { echo "error: $missing scenario(s) gave no result" >&2; exit 1; }
