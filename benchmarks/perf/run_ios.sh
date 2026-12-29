#!/usr/bin/env bash
# Runs the workloads on a physical iPhone or iPad and leaves one log for each launch.
#
#   NEVER RUN: written without an iOS device at hand. The build step has been checked, and nothing after it.
#   Expect to fix it on first use, and delete this note when a run has passed `perf.py verify`.
#
#   SCION_BENCH_PROFILE=dev.mobileprovision SCION_BENCH_IDENTITY="Apple Development: ..." \
#   SCION_BENCH_DEVICE=<udid> ./run_ios.sh <log folder> [runs] [seconds] [workload:arm ...]
#
# Then: ./perf.py ios --out results/<name>.json --model iPhone17,1 --os 26.2 <log folder>/*.log
# There is no simulator mode on purpose. The app says which it is, and perf.py asks it.
# BUILD_ONLY=1 stops after the build and needs none of the variables.
set -euo pipefail

LOGS=${1:?usage: run_ios.sh <log folder> [runs] [seconds] [workload:arm ...]}
RUNS=${2:-5}
SECONDS_MEASURED=${3:-8}
shift $(($# < 3 ? $# : 3))
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
APP=$ROOT/benchmarks/perf/app
export IPHONEOS_DEPLOYMENT_TARGET=${IPHONEOS_DEPLOYMENT_TARGET:-15.0}

SOURCE=$(python3 -I "$ROOT/benchmarks/perf/perf.py" source)
TREE=$(python3 -I "$ROOT/benchmarks/perf/perf.py" source --tree)
(cd "$APP" && SCION_PERF_SOURCE=$SOURCE cargo build --release --locked --bin scion-perf --target aarch64-apple-ios)
[[ $(python3 -I "$ROOT/benchmarks/perf/perf.py" source --tree) == "$TREE" ]] || { echo "the checkout changed during the build: run it again" >&2; exit 1; }
BIN=$APP/target/aarch64-apple-ios/release/scion-perf
xcrun vtool -show-build "$BIN" | grep -q 'platform IOS$' || { echo "$BIN is not an iOS device binary" >&2; exit 1; }
[[ -z ${BUILD_ONLY:-} ]] || { ls -l "$BIN"; exit 0; }

: "${SCION_BENCH_PROFILE:?}" "${SCION_BENCH_IDENTITY:?}" "${SCION_BENCH_DEVICE:?}"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
security cms -D -i "$SCION_BENCH_PROFILE" > "$WORK/profile.plist"
APP_ID=$(plutil -extract Entitlements.application-identifier raw "$WORK/profile.plist")
BUNDLE=${APP_ID#*.}
BUNDLE_DIR=$WORK/ScionPerf.app
mkdir -p "$BUNDLE_DIR" "$LOGS"
cp "$BIN" "$BUNDLE_DIR/scion-perf"
sed -e 's#<string>scion-app</string>#<string>scion-perf</string>#' "$ROOT/templates/ios-shell.app/Info.plist" > "$BUNDLE_DIR/Info.plist"
/usr/libexec/PlistBuddy -c "Set :CFBundleIdentifier $BUNDLE" "$BUNDLE_DIR/Info.plist"
cp "$SCION_BENCH_PROFILE" "$BUNDLE_DIR/embedded.mobileprovision"
plutil -extract Entitlements xml1 -o "$WORK/entitlements.plist" "$WORK/profile.plist"
codesign --force --sign "$SCION_BENCH_IDENTITY" --entitlements "$WORK/entitlements.plist" --timestamp=none "$BUNDLE_DIR"
xcrun devicectl device install app --device "$SCION_BENCH_DEVICE" "$BUNDLE_DIR" >/dev/null

CASES=("$@")
if [[ ${#CASES[@]} -eq 0 ]]; then
  # The iOS mounter has these native components and no others; perf.py refuses the rest anyway.
  # touch_scroll and keyboard need a finger, and nothing on this Mac can put one on a phone.
  CASES=(idle:custom list_scroll:custom navigation:custom glass_shader:custom glass_chrome:custom image_grid:custom
    motion_swarm:custom motion_retarget:custom charts:custom state_fanout:custom scroll_motion_state:custom)
  for pair in pair_switch pair_progress pair_sheet pair_tab_bar pair_app_bar; do CASES+=("$pair:custom" "$pair:native"); done
fi
missing=0
for run in $(seq 1 "$RUNS"); do
  ORDER=("${CASES[@]}")
  if ((run % 2 == 0)); then
    ORDER=()
    for ((i = ${#CASES[@]} - 1; i >= 0; i--)); do ORDER+=("${CASES[i]}"); done
  fi
  for case in "${ORDER[@]}"; do
    log=$LOGS/${case/:/-}-$run.log
    echo "run $run/$RUNS $case"
    xcrun devicectl device process launch --device "$SCION_BENCH_DEVICE" --terminate-existing --console \
      --environment-variables "{\"SCION_BENCH\":\"perf:$case\",\"SCION_BENCH_REPORT_SECONDS\":\"$SECONDS_MEASURED\",\"SCION_PERF_OVERLAY\":\"0\"}" \
      "$BUNDLE" > "$log" 2>&1 &
    pid=$!
    for _ in $(seq 1 $((${SECONDS_MEASURED%.*} + 40))); do
      grep -q '"event":"done"' "$log" && break
      sleep 1
    done
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
    grep -q '"event":"done"' "$log" || { echo "  no result (see $log)"; missing=$((missing + 1)); }
  done
done
echo "logs in $LOGS"
[[ $missing == 0 ]] || { echo "error: $missing launch(es) gave no result" >&2; exit 1; }
