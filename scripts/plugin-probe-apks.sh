#!/usr/bin/env bash
# Builds `examples/plugin-probe` for an Android device four times, to see one plugin work and the ways in which it
# must say that it does not (docs/evidence/framework-09/plugin-bridge/device-power-android.md):
#
#   whole.apk      `scion ship`, with the adapter as it is
#   gap.apk        `scion ship`, with `battery_state` taken out of the adapter's table
#   absent.apk     `scion ship`, with the adapter kept as a template in `adapters/`, as in every plugin whose Android
#                  half nobody has written
#   script.apk     scripts/package-android-apk.sh, which compiles no adapter and says so
#
# In the first three the app's library and the runner are the same, byte for byte: only the second dex differs.
# This checks that. They are signed with a debug key.
#
# usage: scripts/plugin-probe-apks.sh <out-dir> <scion binary>
set -euo pipefail

OUT="${1:?usage: plugin-probe-apks.sh <out-dir> <scion binary>}"
SCION="${2:?usage: plugin-probe-apks.sh <out-dir> <scion binary>}"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PLUGIN="$ROOT/examples/plugin-probe/.scion/plugins/scion-plugin-device-power"
ADAPTER="$PLUGIN/native/android/DevicePowerPlugin.java"
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
cd "$ROOT"

ship() {
    "$SCION" ship --platform android --format apk --ad-hoc --dir examples/plugin-probe --package plugin-probe \
        --out-dir "$OUT/ship"
    mv "$OUT/ship/plugin-probe.apk" "$OUT/$1.apk"
}

ship whole

KEPT="$(mktemp -d)"
TEMPLATE="$PLUGIN/adapters/android/DevicePowerPlugin.java.tmpl"
cp "$ADAPTER" "$PLUGIN/src/lib.rs" "$KEPT"
put_back() {
    mkdir -p "$(dirname "$ADAPTER")"
    cp "$KEPT/DevicePowerPlugin.java" "$ADAPTER"
    cp "$KEPT/lib.rs" "$PLUGIN/src/lib.rs"
    rm -rf "$PLUGIN/adapters/android"
}
# `scion ship` leaves its symbols and its record of the ABI in the app, which is an example here.
trap 'put_back; rm -rf "$KEPT" examples/plugin-probe/dist examples/plugin-probe/scion-abi.lock' EXIT
grep -v 'method("battery_state call' "$KEPT/DevicePowerPlugin.java" > "$ADAPTER"
[ "$(($(wc -l < "$KEPT/DevicePowerPlugin.java") - $(wc -l < "$ADAPTER")))" = 1 ] || { echo "error: the adapter has no line for battery_state" >&2; exit 1; }
ship gap
put_back

mkdir -p "$(dirname "$TEMPLATE")"
mv "$ADAPTER" "$TEMPLATE"
sed 's#"../native/android/DevicePowerPlugin.java"#"../adapters/android/DevicePowerPlugin.java.tmpl"#' "$KEPT/lib.rs" > "$PLUGIN/src/lib.rs"
ship absent
put_back

SCION_APK_RELEASE=1 scripts/package-android-apk.sh plugin-probe plugin_probe target/android/plugin-probe.apk
mv target/android/plugin-probe.apk "$OUT/script.apk"

for apk in whole gap absent script; do
    echo "$apk.apk $(shasum -a 256 "$OUT/$apk.apk" | cut -d ' ' -f 1)"
    for file in classes.dex classes2.dex lib/arm64-v8a/libplugin_probe.so; do
        if unzip -l "$OUT/$apk.apk" "$file" > /dev/null 2>&1; then
            echo "  $file $(unzip -p "$OUT/$apk.apk" "$file" | shasum -a 256 | cut -d ' ' -f 1)"
        else
            echo "  $file is not in it"
        fi
    done
done
echo "scion.lock $(sed -n 's/^android_dex_sha256 = "\(.*\)"$/\1/p' scion.lock)"

inside() { unzip -p "$OUT/$1.apk" "$2" | shasum -a 256; }
for file in classes.dex lib/arm64-v8a/libplugin_probe.so; do
    for apk in gap absent; do
        [ "$(inside whole "$file")" = "$(inside "$apk" "$file")" ] || { echo "error: $file of $apk.apk is another" >&2; exit 1; }
    done
done
echo "the library and the runner of whole, gap and absent are the same"
