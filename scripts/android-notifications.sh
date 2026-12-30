#!/bin/bash
# Notifications on an Android emulator, in one go: shown, tapped cold, warm and behind a sign-in, answered from the shade
# with the app closed, and kept over a restart. `examples/notifications` is the app, and it writes down what it was told.
#
#   scripts/android-notifications.sh <serial>       # an emulator that is up, with API 33 or later
#
# It prints one line for each check, `passed` or `failed`, and ends with 1 if one failed. A screenshot of each step is in
# the folder that it names at the end. The taps are made in the shade itself, by what is written there.
set -u
serial=${1:?usage: $0 <serial of an emulator>}
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
app=dev.scion.notifications
out=$(mktemp -d "${TMPDIR:-/tmp}/scion-notifications.XXXXXX"); failed=0
on() { adb -s "$serial" "$@"; }
sh() { on shell "$@"; }
case "$(sh getprop ro.kernel.qemu | tr -d '\r')" in 1) ;; *) echo "$serial is no emulator, and this restarts it"; exit 2;; esac

shot() { on exec-out screencap -p > "$out/$1.png"; }
check() { if [ "$2" = 0 ]; then echo "passed  $1"; else echo "failed  $1"; failed=1; fi; }
# The middle of the first thing on the screen whose text, description or resource id has $1 in it.
where() {
  sh uiautomator dump /sdcard/scion.xml >/dev/null 2>&1
  sh cat /sdcard/scion.xml | tr '>' '\n' | grep -F -- "$1" | head -1 |
    sed -n 's/.*bounds="\[\([0-9]*\),\([0-9]*\)\]\[\([0-9]*\),\([0-9]*\)\]".*/\1 \2 \3 \4/p' | awk '{print int(($1+$3)/2), int(($2+$4)/2)}'
}
tap() { # waits up to ten seconds for it
  for _ in 1 2 3 4 5 6 7 8 9 10; do at=$(where "$1"); [ -n "$at" ] && { sh input tap $at; return 0; }; sleep 1; done
  echo "        nothing on the screen says: $1"; return 1
}
sees() { for _ in 1 2 3 4 5 6 7 8 9 10; do [ -n "$(where "$1")" ] && return 0; sleep 1; done; return 1; }
heard() { for _ in 1 2 3 4 5 6 7 8 9 10; do sh run-as $app cat files/scion-kv.json 2>/dev/null | grep -qF -- "$1" && return 0; sleep 1; done; return 1; }
open_app() { sh monkey -p $app -c android.intent.category.LAUNCHER 1 >/dev/null 2>&1; sleep 3; }
shade() { sh cmd statusbar expand-notifications; sleep 1; }
end_process() { sh input keyevent HOME; sleep 1; sh am kill $app; sleep 1; [ -z "$(sh pidof $app | tr -d '\r')" ]; }

cd "$root" || exit 2
cargo run -q -p scion-cli --bin scion -- dev --once --platform android --package notifications || exit 2
sh pm clear $app >/dev/null; open_app
tap "Allow notifications"; tap "Allow"; heard "allow: Authorized"; check "the user's answer comes back" $?

tap "Order update in 5 s"; sleep 6; shade; sees "Your order is on its way"; r=$?; shot shown; check "shown while the app is open" $r
tap "Your order is on its way"; sees "Order 42"; r=$?; shot warm; check "a tap opens the order, warm" $r

open_app; sh input keyevent BACK; sleep 1; open_app
tap "Order update in 5 s"; end_process; check "the process has ended" $?
sleep 8; shade; sees "Your order is on its way"; r=$?; shot closed; check "it comes with the app closed" $r
tap "Your order is on its way"; sees "Order 42"; r=$?; shot cold; check "a tap opens the order, cold" $r

open_app; sh input keyevent BACK; sleep 1; open_app
tap "Order update in 5 s"; tap "Sign out"; end_process; sleep 8; shade
tap "Your order is on its way"; sees "A notification that you tap now"; r=$?; shot gate; check "a tap waits behind the sign-in" $r
tap "Sign in"; sees "Order 42"; r=$?; shot behind; check "and opens the order after it" $r

open_app; sh input keyevent BACK; sleep 1; open_app
tap "Message in 5 s"; end_process; sleep 8; shade; tap "Reply"; sleep 1; sh input text OnMyWay; sleep 1; tap "Send" || sh input keyevent ENTER
heard 'button answer: chat-7 with \"OnMyWay\"'; r=$?; shot reply; check "a typed answer reaches the app with no screen" $r

open_app; tap "Quiet tip, every day"; tap "Work in the background"; heard "requested"; check "work was requested" $?
on reboot; on wait-for-device; until [ "$(sh getprop sys.boot_completed | tr -d '\r')" = 1 ]; do sleep 2; done; sleep 20
sh dumpsys alarm | grep -q "$app"; check "the daily one is set again after a restart" $?
sh dumpsys jobscheduler | grep -q "$app/dev.scion.runner.ScionJobService"; check "the work is still requested" $?
job=$(sh dumpsys jobscheduler | sed -n "s/.*JOB #u0a[0-9]*\/\([0-9]*\):.*$app.*/\1/p" | head -1)
sh cmd jobscheduler run -f $app "$job" >/dev/null; heard "ran dev.scion.notifications"; check "it runs with no screen" $?
echo "pictures: $out"
exit $failed
