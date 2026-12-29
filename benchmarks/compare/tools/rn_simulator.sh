#!/usr/bin/env bash
# React Native release build on the booted Simulator: runs the scenarios of rn_bench/App.tsx and
# collects what the app POSTs to 127.0.0.1:9898: its own `SCION_COMPARE` line (JS-thread rAF) and
# the shared CADisplayLink probe's `SCION_FRAMES` line, merged by merge_frames.py (the probe's
# frame statistics win). Build first (see README).
#
#   tools/rn_simulator.sh [seconds]      (RESULTS=path.jsonl appends there instead)
set -euo pipefail
SECONDS_MEASURED=${1:-10}
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../../.." && pwd)
APP="$ROOT/benchmarks/compare/rn_bench/ios/build/Build/Products/Release-iphonesimulator/RNBench.app"
ID=org.reactjs.native.example.RNBench
WORK=${TMPDIR:-/tmp}/scion-compare-sim
mkdir -p "$WORK"
if [[ -n "${RESULTS:-}" ]]; then
  OUT=$RESULTS
else
  OUT="$WORK/rn.jsonl"
  : > "$OUT"
fi
RAW="$WORK/rn-raw.log"
: > "$RAW"
python3 -I -c '
import http.server, sys
raw = sys.argv[1]
class H(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", 0))).decode()
        with open(raw, "a") as f:
            f.write(body.rstrip("\n") + "\n")
        self.send_response(200); self.end_headers()
    def log_message(self, *a): pass
http.server.HTTPServer(("127.0.0.1", 9898), H).serve_forever()' "$RAW" &
SERVER=$!
trap 'kill $SERVER 2>/dev/null || true' EXIT
xcrun simctl install booted "$APP"
missing=0
for scenario in ${SCENARIOS:-virtual_list_1000 theme_rebuild hero_morph glass_shader_scroll}; do
  echo "    react-native / $scenario (${SECONDS_MEASURED}s + warm-up)"
  : > "$RAW"
  xcrun simctl launch --terminate-running-process booted "$ID" -SCION_BENCH "$scenario" -SCION_BENCH_SECONDS "$SECONDS_MEASURED" >/dev/null
  for _ in $(seq 1 $((SECONDS_MEASURED + 30))); do
    grep -q 'SCION_COMPARE' "$RAW" && grep -q 'SCION_FRAMES' "$RAW" && break
    sleep 1
  done
  xcrun simctl terminate booted "$ID" >/dev/null 2>&1 || true
  cp "$RAW" "$WORK/react-native-$scenario.log"
  python3 -I "$HERE/merge_frames.py" --on simulator react-native "$scenario" "$RAW" >> "$OUT" || { echo "      no result (see $WORK/react-native-$scenario.log)"; missing=$((missing + 1)); }
done
[[ -n "${RESULTS:-}" ]] || python3 -I "$HERE/table.py" "$OUT"
[[ $missing == 0 ]] || { echo "error: $missing scenario(s) gave no result" >&2; exit 1; }
