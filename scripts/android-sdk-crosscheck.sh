#!/usr/bin/env bash
# Asks Android's own services what an `sdk::*` call actually did.
#
# Every Android backend in `crates/scion-android/src/sdk/mod.rs` whose trait method returns `()`
# reaches Java through `tell_host(..)`: the caller hears nothing, and a call that raised
# `NoSuchMethodError` or `SecurityException` is a line in logcat. Whether one that raised nothing did
# its work is known only to these services, which can be asked from outside.
#
# usage: scripts/android-sdk-crosscheck.sh <out-dir> [serial]
set -u

OUT="${1:?usage: android-sdk-crosscheck.sh <out-dir> [serial]}"
SERIAL="${2:-emulator-5554}"
SDK="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
ADB="$SDK/platform-tools/adb"
PKG=com.scion.android_contract_probe

mkdir -p "$OUT"
sh_() { "$ADB" -s "$SERIAL" shell "$@"; }

{
echo "=== sdk cross-check at $(date -u +%FT%TZ)"

echo
echo "--- clipboard (sdk::clipboard::set_string -> ClipboardManager) ---"
# `set_string` returns nothing. The probe reads it back through `get_string`, and this is the
# second, independent witness: the system's own clipboard service.
sh_ cmd clipboard get-primary-clip 2>&1 | head -5 || echo "unsupported: no clipboard shell command on this build"
sh_ dumpsys clipboard 2>&1 | head -25

echo
echo "--- vibrator (sdk::haptics::impact -> Vibrator.vibrate) ---"
# The caller of `impact` hears nothing: `haptics::check()` and logcat say what stood in the way.
sh_ dumpsys vibrator_manager 2>&1 | grep -iA 3 "previous vibrations\|Vibration\|PREVIOUS" | head -40

echo
echo "--- notifications (sdk::push -> NotificationManager) ---"
sh_ "dumpsys notification --noredact" 2>&1 | grep -B 2 -A 8 "$PKG" | head -40
echo "channels:"
sh_ "cmd notification list_channels $PKG" 2>&1 | head -10 || true
echo "permission state:"
sh_ "dumpsys package $PKG" 2>&1 | grep -A 30 "runtime permissions" | head -20

echo
echo "--- declared permissions (what the packaged manifest asked for) ---"
sh_ "dumpsys package $PKG" 2>&1 | grep -A 20 "requested permissions" | head -24

echo
echo "--- keep awake (sdk::system_ui::set_keep_awake -> FLAG_KEEP_SCREEN_ON) ---"
# The flag is on the window, not a wake lock, so `dumpsys window` is where it shows.
sh_ dumpsys window 2>&1 | grep -B 3 -A 3 "KEEP_SCREEN_ON" | head -20
sh_ dumpsys power 2>&1 | grep -iA 6 "wake locks" | head -14

echo
echo "--- network (sdk::network::status -> ConnectivityManager) ---"
sh_ dumpsys connectivity 2>&1 | grep -iE "^(Active default network|NetworkAgentInfo)" | head -8

echo
echo "--- device (sdk::device::info -> Build, BatteryManager) ---"
for prop in ro.product.brand ro.product.manufacturer ro.product.model ro.build.version.release; do
    echo "$prop = $(sh_ getprop $prop)"
done
sh_ dumpsys battery 2>&1 | grep -iE "level|scale" | head -4

echo
echo "--- IME (the keyboard inset ScionHost feeds into the viewport) ---"
sh_ dumpsys input_method 2>&1 | grep -iE "mInputShown|mImeWindowVis|mLastImeTargetWindow" | head -6
sh_ dumpsys window 2>&1 | grep -iE "InputMethod.*frame|imeInsets|mImeInsetsConsumed" | head -8
} > "$OUT/sdk-crosscheck.txt" 2>&1

echo "wrote $OUT/sdk-crosscheck.txt ($(wc -l < "$OUT/sdk-crosscheck.txt") lines)"
