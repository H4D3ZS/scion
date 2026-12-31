#!/usr/bin/env bash
# usage: scripts/restoration-point-android.sh <package> [name]
#
# One point of a walk through an app on the emulator: reads what is on the screen, leaves the app, has the system end its
# process (`am kill`, which only ends what is in the background, as the system does), opens it again from its icon and
# reads the screen once more. Prints what is gone and what is new; exits 0 when nothing is, 1 when something is, and 2 when
# there is no result. Take the app to the next point by hand or with the device tools, and run it again: twenty times is
# the acceptance of framework-10. Install the app from a build made in its own directory: from the root of the repository
# Scion does not read its scion.toml.
set -euo pipefail
package=${1:?usage: $0 <package> [name]}; name=${2:-here}
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
process() { adb shell pidof "$package" | tr -d '\r' || true; }
wait_for() { for _ in $(seq 40); do "$@" && return 0; sleep 0.25; done; return 1; }
# Every text, name and switch on the screen. The system bars are of another package.
# The dump says that it failed and exits with 0, so the last one goes first: read again, it would say that all is as it was.
shown() {
  adb shell rm -f /sdcard/scion-restoration.xml
  adb shell uiautomator dump /sdcard/scion-restoration.xml >/dev/null || true
  { adb exec-out cat /sdcard/scion-restoration.xml 2>/dev/null || true; } | tr '>' '\n' | { grep "package=\"$package\"" || true; } \
    | sed -E 's/.* text="([^"]*)".* content-desc="([^"]*)".* checked="([^"]*)".* selected="([^"]*)".*/\1|\2|\3|\4/' \
    | { grep -v '^||false|false$' || true; } | sort > "$1"
}
before=$(process); [ -n "$before" ] || { echo "$package is not running"; exit 2; }
shown "$work/before"; [ -s "$work/before" ] || { echo "nothing of $package is on the screen"; exit 2; }
adb shell input keyevent KEYCODE_HOME
# The state is saved when the activity stops.
wait_for sh -c "! adb shell dumpsys activity activities | grep -q 'topResumedActivity.*$package/'" || { echo "the app does not leave the screen"; exit 2; }
sleep 1
adb shell am kill "$package"
wait_for sh -c "[ -z \"\$(adb shell pidof $package | tr -d '\r')\" ]" || { echo "$name: the system did not end the process: not a result"; exit 2; }
adb shell monkey -p "$package" -c android.intent.category.LAUNCHER 1 >/dev/null 2>&1
wait_for sh -c "[ -n \"\$(adb shell pidof $package | tr -d '\r')\" ]" || { echo "$name: it does not start"; exit 1; }
sleep 2
shown "$work/after"; [ -s "$work/after" ] || { echo "$name: nothing of $package can be read after the start: not a result"; exit 2; }
if diff "$work/before" "$work/after" > "$work/diff"; then
  echo "$name: as it was, $(wc -l < "$work/after" | tr -d ' ') things on the screen (process $before is now $(process))"
else
  echo "$name: DIFFERENT"; cat "$work/diff"; exit 1
fi
