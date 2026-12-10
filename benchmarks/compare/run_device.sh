#!/usr/bin/env bash
# Scion vs Flutter on a physical iPhone: the same four scenarios (scion_ui::bench and its Flutter
# twin in flutter_bench/), measured by each app from its own frame telemetry after a 2s warm-up,
# printed as `SCION_COMPARE {json}` and collected from the app console.
#
#   SCION_BENCH_PROFILE=path/to/dev.mobileprovision \
#   SCION_BENCH_IDENTITY="Apple Development: ..."      \
#   [SCION_BENCH_KEYCHAIN=path.keychain-db] [SCION_BENCH_DEVICE=<udid|name>] \
#   [SCION_BENCH_PREPARE_ONLY=1  (build and sign only)] \
#   benchmarks/compare/run_device.sh [seconds]
#
# Both apps are installed under the profile's bundle id (one at a time), so an app already
# installed with that id on the device is replaced. The device must be unlocked.
# Release builds of both: Scion with the `devtools` feature (its frame telemetry), Flutter in
# release mode (its `FrameTiming` callbacks work there). Each pays for its own instrumentation.
set -euo pipefail

SECONDS_MEASURED=${1:-10}
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
WORK=${TMPDIR:-/tmp}/scion-compare
PROFILE=${SCION_BENCH_PROFILE:?set SCION_BENCH_PROFILE to an iOS development .mobileprovision that includes the device}
IDENTITY=${SCION_BENCH_IDENTITY:?set SCION_BENCH_IDENTITY to a codesigning identity (name or SHA-1)}
KEYCHAIN_ARGS=()
[[ -n "${SCION_BENCH_KEYCHAIN:-}" ]] && KEYCHAIN_ARGS=(--keychain "$SCION_BENCH_KEYCHAIN")
DEVICE=${SCION_BENCH_DEVICE:-$(xcrun devicectl list devices 2>/dev/null | awk '/available \(paired\)/ {print $3; exit}')}
[[ -n "$DEVICE" ]] || { echo "no paired, available device (xcrun devicectl list devices)"; exit 1; }
FLUTTER=${FLUTTER:-flutter}
SCENARIOS=(virtual_list_1000 theme_rebuild hero_morph glass_shader_scroll)

rm -rf "$WORK" && mkdir -p "$WORK"
security cms -D -i "$PROFILE" > "$WORK/profile.plist"
APP_ID=$(plutil -extract Entitlements.application-identifier raw "$WORK/profile.plist")
TEAM=${APP_ID%%.*}
BUNDLE=${APP_ID#*.}
cat > "$WORK/ent.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>application-identifier</key><string>$APP_ID</string>
  <key>com.apple.developer.team-identifier</key><string>$TEAM</string>
  <key>get-task-allow</key><true/>
</dict></plist>
EOF

sign() { # app
  local app=$1
  cp "$PROFILE" "$app/embedded.mobileprovision"
  /usr/libexec/PlistBuddy -c "Set :CFBundleIdentifier $BUNDLE" "$app/Info.plist"
  if [[ -d "$app/Frameworks" ]]; then
    for fw in "$app"/Frameworks/*; do
      codesign --force --sign "$IDENTITY" "${KEYCHAIN_ARGS[@]}" --timestamp=none "$fw"
    done
  fi
  codesign --force --sign "$IDENTITY" "${KEYCHAIN_ARGS[@]}" --entitlements "$WORK/ent.plist" --timestamp=none "$app"
}

echo "[*] Scion: release + devtools build of scion-gallery (aarch64-apple-ios)"
BIN=$(cd "$ROOT" && cargo build --release --target aarch64-apple-ios -p scion-gallery --bin scion-gallery \
  --features scion-gallery/devtools --message-format=json 2>/dev/null \
  | python3 -I -c 'import sys,json
for l in sys.stdin:
    try: m=json.loads(l)
    except ValueError: continue
    if m.get("reason")=="compiler-artifact" and m.get("executable"): print(m["executable"])' | tail -1)
SCION_APP="$WORK/scion/ScionBench.app"
mkdir -p "$SCION_APP"
cp "$BIN" "$SCION_APP/scion-gallery"
sed -e 's#<string>scion-app</string>#<string>scion-gallery</string>#' "$ROOT/templates/ios-shell.app/Info.plist" > "$SCION_APP/Info.plist"
sign "$SCION_APP"

echo "[*] Flutter: release build of flutter_bench (iphoneos)"
(cd "$ROOT/benchmarks/compare/flutter_bench" && "$FLUTTER" build ios --release --no-codesign >/dev/null)
FLUTTER_APP="$WORK/flutter/Runner.app"
mkdir -p "$WORK/flutter"
cp -R "$ROOT/benchmarks/compare/flutter_bench/build/ios/iphoneos/Runner.app" "$FLUTTER_APP"
sign "$FLUTTER_APP"

if [[ -n "${SCION_BENCH_PREPARE_ONLY:-}" ]]; then
  codesign --verify --deep --strict "$SCION_APP" && codesign --verify --deep --strict "$FLUTTER_APP"
  echo "[+] prepared and signed: $SCION_APP, $FLUTTER_APP (bundle id $BUNDLE); nothing installed"
  exit 0
fi

RESULTS="$WORK/results.jsonl"
: > "$RESULTS"
run() { # framework app
  local framework=$1 app=$2
  echo "[*] installing $framework"
  xcrun devicectl device install app --device "$DEVICE" "$app" >/dev/null
  for scenario in "${SCENARIOS[@]}"; do
    echo "    $framework / $scenario (${SECONDS_MEASURED}s + warm-up)"
    local log="$WORK/$framework-$scenario.log"
    xcrun devicectl device process launch --device "$DEVICE" --terminate-existing --console \
      --environment-variables "{\"SCION_BENCH\":\"$scenario\",\"SCION_BENCH_REPORT_SECONDS\":\"$SECONDS_MEASURED\",\"SCION_PERF_OVERLAY\":\"0\"}" \
      "$BUNDLE" > "$log" 2>&1 &
    local pid=$!
    for _ in $(seq 1 $((SECONDS_MEASURED + 20))); do
      grep -q 'SCION_COMPARE' "$log" 2>/dev/null && break
      sleep 1
    done
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
    grep -o 'SCION_COMPARE {.*}' "$log" | head -1 | sed 's/^SCION_COMPARE //' >> "$RESULTS" || echo "      no result (see $log)"
  done
}
run scion "$SCION_APP"
run flutter "$FLUTTER_APP"

python3 -I - "$RESULTS" <<'EOF'
import json, sys
rows = [json.loads(l) for l in open(sys.argv[1]) if l.strip()]
by = {(r["framework"], r["scenario"]): r for r in rows}
print()
print(f'{"scenario":22} {"framework":8} {"hz":>4} {"frames":>6} {"p50":>6} {"p95":>6} {"p99":>6} {"p99.9":>6} {"dropped":>7} {"work p99":>8} {"memory MB":>9}')
for scenario in ["virtual_list_1000", "theme_rebuild", "hero_morph", "glass_shader_scroll"]:
    for fw in ["scion", "flutter"]:
        r = by.get((fw, scenario))
        if not r:
            print(f"{scenario:22} {fw:8} (no result)")
            continue
        i, w = r["interval_ms"], r["work_ms"]
        mem = r.get("peak_footprint_mb", r.get("peak_rss_mb", 0))
        print(f'{scenario:22} {fw:8} {r["hz"]:>4} {r["frames"]:>6} {i["p50"]:>6.2f} {i["p95"]:>6.2f} {i["p99"]:>6.2f} {i["p999"]:>6.2f} {r["dropped"]:>7} {w["p99"]:>8.2f} {mem:>9.1f}')
print("\nframe intervals in ms; work = Scion Rust state+layout+mount / Flutter build+raster per frame;")
print("memory = Scion phys_footprint / Flutter RSS (peak).")
EOF
echo "raw results: $RESULTS"
