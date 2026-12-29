#!/usr/bin/env bash
# Builds target/ios-sim/NativeInput.app for the iOS Simulator, from the static app shell. No Xcode project.
set -euo pipefail
cd "$(dirname "$0")/../.."
binary="$(cargo build -p native-input --bin native-input --features acceptance --release --target aarch64-apple-ios-sim \
    --message-format=json-render-diagnostics |
    python3 -c 'import json, sys; print([e for e in (json.loads(l).get("executable") for l in sys.stdin) if e][-1])')"
app=target/ios-sim/NativeInput.app
rm -rf "$app"
mkdir -p "$(dirname "$app")"
cp -R templates/ios-shell.app "$app"
cp "$binary" "$app/native-input"
/usr/libexec/PlistBuddy -c 'Set :CFBundleExecutable native-input' -c 'Set :CFBundleIdentifier com.scion.native-input' \
    -c 'Set :CFBundleName NativeInput' "$app/Info.plist"
codesign -s - -f "$app"
echo "$app"
