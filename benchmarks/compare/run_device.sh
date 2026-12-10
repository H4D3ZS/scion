#!/usr/bin/env bash
# Scion vs Flutter vs React Native on a physical iPhone: the same four scenarios (scion_ui::bench
# and its twins in flutter_bench/ and rn_bench/), collected from the app console after a 2s
# warm-up. Frame statistics come from the same main-run-loop CADisplayLink probe in every app
# (`SCION_FRAMES`: ios_probe/ScionFrameProbe.swift in Flutter and React Native, its Rust port
# crates/scion-ios/src/frame_probe.rs in Scion); tools/merge_frames.py merges it with each app's
# own `SCION_COMPARE` report (work per frame, memory).
#
#   SCION_BENCH_PROFILE=path/to/dev.mobileprovision \
#   SCION_BENCH_IDENTITY="Apple Development: ..."      \
#   [SCION_BENCH_KEYCHAIN=path.keychain-db] [SCION_BENCH_DEVICE=<udid|name>] \
#   [SCION_BENCH_PREPARE_ONLY=1  (build and sign only)] \
#   benchmarks/compare/run_device.sh [seconds]
#
# All apps are installed under the profile's bundle id (one at a time), so an app already
# installed with that id on the device is replaced. The device must be unlocked.
# Release builds of all three: Scion with the `devtools` feature (its frame telemetry), Flutter
# in release (AOT) mode, React Native in Release (Hermes bytecode bundle). React Native's own
# report goes to 127.0.0.1, which a phone cannot reach, so on a device it has probe numbers only.
# FRAMEWORKS="scion flutter react-native" selects which to run.
set -euo pipefail

SECONDS_MEASURED=${1:-10}
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
TOOLS="$ROOT/benchmarks/compare/tools"
FRAMEWORKS=${FRAMEWORKS:-scion flutter react-native}
WORK=${TMPDIR:-/tmp}/scion-compare
PROFILE=${SCION_BENCH_PROFILE:?set SCION_BENCH_PROFILE to an iOS development .mobileprovision that includes the device}
IDENTITY=${SCION_BENCH_IDENTITY:?set SCION_BENCH_IDENTITY to a codesigning identity (name or SHA-1)}
KEYCHAIN_ARGS=()
[[ -n "${SCION_BENCH_KEYCHAIN:-}" ]] && KEYCHAIN_ARGS=(--keychain "$SCION_BENCH_KEYCHAIN")
DEVICE=${SCION_BENCH_DEVICE:-$(xcrun devicectl list devices 2>/dev/null | awk '/available \(paired\)/ {print $3; exit}')}
[[ -n "$DEVICE" ]] || { echo "no paired, available device (xcrun devicectl list devices)"; exit 1; }
FLUTTER=${FLUTTER:-flutter}
read -r -a SCENARIOS <<< "${SCENARIOS:-virtual_list_1000 theme_rebuild hero_morph glass_shader_scroll}"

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

echo "[*] React Native: Release build of rn_bench (iphoneos)"
(cd "$ROOT/benchmarks/compare/rn_bench/ios" && xcodebuild -workspace RNBench.xcworkspace -scheme RNBench \
  -configuration Release -sdk iphoneos -derivedDataPath build CODE_SIGNING_ALLOWED=NO -quiet)
RN_APP="$WORK/react-native/RNBench.app"
mkdir -p "$WORK/react-native"
cp -R "$ROOT/benchmarks/compare/rn_bench/ios/build/Build/Products/Release-iphoneos/RNBench.app" "$RN_APP"
sign "$RN_APP"

if [[ -n "${SCION_BENCH_PREPARE_ONLY:-}" ]]; then
  for app in "$SCION_APP" "$FLUTTER_APP" "$RN_APP"; do codesign --verify --deep --strict "$app"; done
  echo "[+] prepared and signed: $SCION_APP, $FLUTTER_APP, $RN_APP (bundle id $BUNDLE); nothing installed"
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
    # The env reaches Scion, Flutter's Dart side and the probe; the launch arguments reach React
    # Native (`Settings`) and the probe through UserDefaults.
    xcrun devicectl device process launch --device "$DEVICE" --terminate-existing --console \
      --environment-variables "{\"SCION_BENCH\":\"$scenario\",\"SCION_BENCH_REPORT_SECONDS\":\"$SECONDS_MEASURED\",\"SCION_PERF_OVERLAY\":\"0\"}" \
      "$BUNDLE" -SCION_BENCH "$scenario" -SCION_BENCH_SECONDS "$SECONDS_MEASURED" > "$log" 2>&1 &
    local pid=$!
    for _ in $(seq 1 $((SECONDS_MEASURED + 20))); do
      case $framework in
        scion | flutter) grep -q 'SCION_COMPARE' "$log" 2>/dev/null && grep -q 'SCION_FRAMES' "$log" && break ;;
        *) grep -q 'SCION_FRAMES' "$log" 2>/dev/null && break ;;
      esac
      sleep 1
    done
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
    python3 -I "$TOOLS/merge_frames.py" "$framework" "$scenario" "$log" >> "$RESULTS" || echo "      no result (see $log)"
  done
}
for framework in $FRAMEWORKS; do
  case $framework in
    scion) run scion "$SCION_APP" ;;
    flutter) run flutter "$FLUTTER_APP" ;;
    react-native) run react-native "$RN_APP" ;;
  esac
done

python3 -I "$TOOLS/table.py" "$RESULTS"
echo "raw results: $RESULTS"
