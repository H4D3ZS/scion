#!/usr/bin/env bash
# React Native release build on the booted Simulator: runs the scenarios of rn_bench/App.tsx and
# collects the result lines it POSTs to 127.0.0.1:9898. Build first (see README).
set -euo pipefail
SECONDS_MEASURED=${1:-10}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
APP="$ROOT/benchmarks/compare/rn_bench/ios/build/Build/Products/Release-iphonesimulator/RNBench.app"
ID=org.reactjs.native.example.RNBench
OUT=${TMPDIR:-/tmp}/scion-compare-sim/rn.jsonl
mkdir -p "$(dirname "$OUT")" && : > "$OUT"
python3 -I -c '
import http.server, sys
out = sys.argv[1]
class H(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", 0))).decode()
        open(out, "a").write(body.replace("SCION_COMPARE ", "") + "\n")
        self.send_response(200); self.end_headers()
    def log_message(self, *a): pass
http.server.HTTPServer(("127.0.0.1", 9898), H).serve_forever()' "$OUT" &
SERVER=$!
trap 'kill $SERVER 2>/dev/null || true' EXIT
xcrun simctl install booted "$APP"
for scenario in virtual_list_1000 theme_rebuild hero_morph glass_shader_scroll; do
  echo "    react-native / $scenario"
  before=$(wc -l < "$OUT")
  xcrun simctl launch --terminate-running-process booted "$ID" -SCION_BENCH "$scenario" -SCION_BENCH_SECONDS "$SECONDS_MEASURED" >/dev/null
  for _ in $(seq 1 $((SECONDS_MEASURED + 30))); do
    [[ $(wc -l < "$OUT") -gt $before ]] && break
    sleep 1
  done
  xcrun simctl terminate booted "$ID" >/dev/null 2>&1 || true
done
cat "$OUT"
