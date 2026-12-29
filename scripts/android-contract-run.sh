#!/usr/bin/env bash
# Installs `android-contract-probe` on a booted Android device and reads back what the host did.
#
# Every stage writes into $OUT, including the ones that fail: a run that went wrong and is
# explained is worth more than a clean sheet, and a discarded one proves nothing either way.
#
# usage: scripts/android-contract-run.sh <out-dir> [serial]
set -u

OUT="${1:?usage: android-contract-run.sh <out-dir> [serial]}"
SERIAL="${2:-emulator-5554}"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SDK="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
ADB="$SDK/platform-tools/adb"
PKG=com.scion.android_contract_probe
ACT="$PKG/dev.scion.runner.ScionActivity"
APK="$ROOT/target/android/android-contract-probe.apk"

mkdir -p "$OUT"
exec > >(tee -a "$OUT/run.log") 2>&1
echo "=== run at $(date -u +%FT%TZ) serial=$SERIAL"

say() { echo; echo "--- $* ---"; }
dev() { "$ADB" -s "$SERIAL" "$@"; }
sh_() { "$ADB" -s "$SERIAL" shell "$@"; }

say "device"
sh_ getprop ro.build.fingerprint
sh_ getprop ro.build.version.sdk
sh_ getprop ro.product.cpu.abi
sh_ wm size
sh_ wm density
echo "font_scale $(sh_ settings get system font_scale)"
echo "night $(sh_ cmd uimode night)"

say "install"
dev install -r -g "$APK" 2>&1 | tail -2

# The hash of the dex that is actually on the device, not of the one in the build directory.
say "runner provenance"
APK_PATH="$(sh_ pm path "$PKG" | sed 's/package://' | tr -d '\r')"
echo "installed at $APK_PATH"
dev pull "$APK_PATH" "$OUT/installed.apk" >/dev/null 2>&1
DEX="$(unzip -p "$OUT/installed.apk" classes.dex | shasum -a 256 | awk '{print $1}')"
LOCK="$(awk -F'"' '/android_dex_sha256/{print $2}' "$ROOT/scion.lock")"
echo "installed dex $DEX"
echo "scion.lock    $LOCK"
if [ "$DEX" = "$LOCK" ]; then echo "provenance: passed"; else echo "provenance: FAILED"; fi

# Only this run's lines are read back: the buffer still holds the previous run's traces.
say "launch"
dev logcat -c
sh_ am force-stop "$PKG"
sh_ am start -W -n "$ACT" 2>&1 | tail -4
sleep 6

say "stage: mount"
python3 "$ROOT/scripts/android-contract-probe.py" --out "$OUT" --serial "$SERIAL" \
    --stage mount --expect "$OUT/expected.txt"

say "logcat after mount"
dev logcat -d -s Scion:V ScionHost:V ScionViewMounter:V AndroidRuntime:E 2>/dev/null | tail -40
echo "--- crash buffer ---"
dev logcat -d -b crash -v brief 2>/dev/null | grep -c "$PKG" | sed 's/^/lines about the probe in the crash log: /'

echo
echo "=== stages after this one are driven by scripts/android-contract-drive.sh"
