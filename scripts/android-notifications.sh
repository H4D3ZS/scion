#!/bin/bash
# Notifications on an Android emulator, in one go: shown, tapped cold, warm and behind a sign-in, answered from the shade
# with the app closed, kept over a restart, a force stop and a clock that is set, and out of the reach of other apps.
# `examples/notifications` is the app, and it writes down what it was told.
#
#   scripts/android-notifications.sh <serial> [part ...]   # an emulator that is up, with API 33 or later, without Play
#
# The parts are: taps answers strangers shared accounts reminders clock stop late restart. Without one, all of them. It prints one line for
# each check, `passed` or `failed`, a line `measured` for what only a system can say, and ends with 1 if one failed. A
# screenshot of each step is in the folder that it names at the end. The taps are made in the shade itself, by what is
# written there. The clock is set, so the image has to allow `adb root`.
set -u
serial=${1:?usage: $0 <serial of an emulator> [part ...]}; shift
parts=${*:-taps answers strangers shared accounts reminders clock stop late restart}
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
app=dev.scion.notifications
out=$(mktemp -d "${TMPDIR:-/tmp}/scion-notifications.XXXXXX"); failed=0
on() { adb -s "$serial" "$@"; }
sh() { on shell "$@"; }
case "$(sh getprop ro.kernel.qemu | tr -d '\r')" in 1) ;; *) echo "$serial is no emulator, and this restarts it"; exit 2;; esac
on root >/dev/null 2>&1; on wait-for-device
[ "$(sh id -u | tr -d '\r')" = 0 ] || { echo "adb is not root on $serial, and the clock cannot be set: take an image without Play"; exit 2; }

shot() { on exec-out screencap -p > "$out/$1.png"; }
check() { if [ "$2" = 0 ]; then echo "passed    $1"; else echo "failed    $1"; failed=1; fi; }
measured() { echo "measured  $1"; }
# The middle of the first thing on the screen whose text, description or resource id has $1 in it.
where() {
  sh uiautomator dump /sdcard/scion.xml >/dev/null 2>&1
  sh cat /sdcard/scion.xml | tr '>' '\n' | grep -F -- "$1" | head -1 |
    sed -n 's/.*bounds="\[\([0-9]*\),\([0-9]*\)\]\[\([0-9]*\),\([0-9]*\)\]".*/\1 \2 \3 \4/p' | awk '{print int(($1+$3)/2), int(($2+$4)/2)}'
}
tap() { for _ in 1 2 3 4 5; do at=$(where "$1"); [ -n "$at" ] && { sh input tap $at; sleep 1; return 0; }; sleep 1; done; echo "not on the screen: $1"; return 1; }
sees() { for _ in 1 2 3 4 5 6 7 8 9 10; do [ -n "$(where "$1")" ] && return 0; sleep 1; done; return 1; }
notes() { sh run-as $app cat files/scion-kv.json 2>/dev/null; }
# $2 is how long to wait, in seconds.
heard() { for _ in $(seq "${2:-10}"); do notes | grep -qF -- "$1" && return 0; sleep 1; done; return 1; }
open_app() { sh monkey -p $app -c android.intent.category.LAUNCHER 1 >/dev/null 2>&1; sleep 3; }
home_screen() { open_app; sh input keyevent BACK; sleep 1; open_app; }
shade() { sh cmd statusbar expand-notifications; sleep 1; }
pid() { sh pidof $app | tr -d '\r'; }
end_process() { sh input keyevent HOME; sleep 1; sh am kill $app; sleep 1; [ -z "$(pid)" ]; }
# The alarms of notifications that are due, as `dumpsys alarm` lists what waits.
alarms() { sh dumpsys alarm | tr -d '\r' | grep -c "tag=\*walarm\*:dev.scion.notification.DUE\|act=dev.scion.notification.DUE"; }
is_shown() { sh dumpsys notification --noredact | tr -d '\r' | grep "NotificationRecord(" | grep "pkg=$app" | grep -q "tag=$1 "; }
answer() { tap "$1"; sleep 1; sh input text "$2"; sleep 1; tap "Send" || sh input keyevent ENTER; }
not_answering() { on logcat -d -b events | grep am_anr | grep -q $app; }
now_ms() { echo $(( $(sh date +%s%3N | tr -d '\r') )); }
set_clock() { sh "date $1" >/dev/null; sh am broadcast -a android.intent.action.TIME_SET >/dev/null 2>&1; sleep 3; }  # MMDDhhmmYYYY.ss

cd "$root" || exit 2
cargo run -q -p scion-cli --bin scion -- dev --once --platform android --package notifications || exit 2
sh settings put global auto_time 0
on logcat -b events -c; sh pm clear $app >/dev/null; open_app
tap "Allow notifications"; tap "Allow"; heard "allow: Authorized"; check "the user's answer comes back" $?

taps() {
  home_screen; tap "Order update in 5 s"; sleep 6; shade; sees "Your order is on its way"; r=$?; shot shown; check "shown while the app is open" $r
  tap "Your order is on its way"; sees "Order 42"; r=$?; shot warm; check "a tap opens the order, warm" $r
  home_screen; tap "Order update in 5 s"; end_process; check "the process has ended" $?
  sleep 8; shade; sees "Your order is on its way"; r=$?; shot closed; check "it comes with the app closed" $r
  tap "Your order is on its way"; sees "Order 42"; r=$?; shot cold; check "a tap opens the order, cold" $r
  home_screen; tap "Order update in 5 s"; tap "My sign-in has run out"; end_process; sleep 8; shade
  tap "Your order is on its way"; sees "A notification that you tap now"; r=$?; shot gate; check "a tap waits behind the sign-in" $r
  tap "Sign in"; sees "Order 42"; r=$?; shot behind; check "and opens the order after it" $r
}

message() { home_screen; tap "Message in 5 s"; end_process; sleep 8; shade; }

answers() {
  message; answer "Reply" OnMyWay
  heard 'button answer: chat-7 with \"OnMyWay\"'; r=$?; shot reply; check "a typed answer reaches the app with no screen" $r
  # What the system is: with 0x10000000 it is a foreground broadcast, which has ten seconds.
  measured "the button's broadcast: $(sh dumpsys activity broadcasts | tr -d '\r' | grep -m1 -A3 'dev.scion.notification.BUTTON' | grep -o 'flg=0x[0-9a-f]*' | head -1)"
  message; answer "Reply in the app" AtSix
  heard 'button write: chat-7 with \"AtSix\"'; r=$?; shot reply-open; check "the text of a button that opens the app is there" $r
  # A handler of twelve seconds. The system waits for less, and must not call the app unresponsive.
  message; answer "Reply" slowOne; heard "began with chat-7"
  heard 'button answer: chat-7 with \"slowOne\"' 20; check "a slow handler comes to its end" $?
  not_answering; [ $? != 0 ]; check "and the system has not called the app unresponsive" $?
  # The process ends in the middle, as the system may do from then on.
  message; answer "Reply" slowTwo; heard "began with chat-7" && sleep 2; sh kill -9 "$(pid)"
  start=$(now_ms); heard 'button answer: chat-7 with \"slowTwo\", given again' 240; r=$?
  check "an answer is given again after the process ended, with nobody opening the app" $r
  [ $r = 0 ] && measured "it was given again and dealt with $(( ($(now_ms) - start) / 1000 )) s after the process ended"
}

# `adb shell` is another app to this one. It knows every name, and not the secret of the install.
strangers() {
  home_screen; before=$(notes)
  sh am start -n $app/dev.scion.runner.ScionActivity --es scion.notification_id chat-7 --es scion.button answer \
    --es scion.payload "'{\"amount\":999}'" --es scion.secret 00000000000000000000000000000000 --es link notifications://orders/7 >/dev/null
  sees "Order 7"; check "a stranger may say where to go" $?
  sleep 3; [ "$(notes)" = "$before" ]; check "and presses no button and taps no notification" $?
  sh am broadcast -n $app/dev.scion.runner.ScionNotificationReceiver -a dev.scion.notification.BUTTON --es scion.button answer 2>&1 | head -1 >"$out/broadcast.txt"
  # A root shell may send to a receiver that is not exported, so the manifest is what counts.
  sh dumpsys package $app | tr -d '\r' | grep -q "ScionNotificationReceiver.*exported=true"; [ $? != 0 ]; check "the receiver is not exported" $?
}

shared() {
  home_screen; sh am start -a android.intent.action.SEND -t text/plain --es android.intent.extra.TEXT https://example.com/parcel -n $app/dev.scion.runner.ScionActivity >/dev/null
  heard "something was shared"; check "the app hears of what was shared" $?
  tap "What was shared with me"; heard "https://example.com/parcel 0 files"; check "and has it" $?
  # A path that this app can read and the sender cannot.
  sh am start -a android.intent.action.SEND -t image/png --eu android.intent.extra.STREAM file:///data/data/$app/files/scion-kv.json -n $app/dev.scion.runner.ScionActivity >/dev/null
  sleep 3; [ -z "$(sh "run-as $app ls no_backup/scion_shared/received" 2>/dev/null)" ]; check "a stranger cannot have it read its own files" $?
}

# Somebody signs out with a reminder that waits, a notification that is shown and an order behind the sign-in.
accounts() {
  home_screen; tap "Quiet tip, every day"; tap "Order update in 5 s"; sleep 6; is_shown order-42; check "an order is shown" $?
  tap "Sign out"; sleep 2; sees "A notification that you tap now"; check "the app starts over at the sign-in" $?
  is_shown order-42; [ $? != 0 ]; check "nothing of the last person is shown" $?
  [ "$(alarms)" = 0 ]; check "and nothing waits" $?
  end_process; open_app; sees "A notification that you tap now"; check "nor after the next start" $?
  tap "Sign in"; sees "Order update in 5 s"; r=$?; shot next; check "the next one begins at the first screen" $r
}

reminders() {
  home_screen; tap "Take everything back"; tap "Quiet tip, every day"; heard "waiting: tip"; end_process
  day=$(sh date +%m%d | tr -d '\r'); year=$(sh date +%Y | tr -d '\r')
  set_clock "${day}0829$year.50"; sleep 45; is_shown tip; r=$?; check "a daily reminder comes at its time" $r
  shade; tap "Thanks"; heard "button thanks: tip"; r=$?; shot thanks; check "its button is heard" $r
  [ "$(alarms)" -ge 1 ]; check "and it comes again tomorrow" $?
}

clock() {
  home_screen; tap "Take everything back"; day=$(sh date +%m%d | tr -d '\r'); year=$(sh date +%Y | tr -d '\r')
  set_clock "${day}0700$year.00"; home_screen; tap "Quiet tip, every day"; end_process
  # Past it, in one step: it is due at that moment.
  set_clock "${day}0900$year.00"; sleep 5; is_shown tip; check "what a set clock went past is shown" $?
  [ "$(alarms)" -ge 1 ]; check "and is set for the next day" $?
  home_screen; tap "Take everything back"; set_clock "${day}0900$year.00"; sh cmd alarm set-timezone Asia/Tokyo >/dev/null 2>&1
  home_screen; tap "Quiet tip, every day"; end_process; sh cmd alarm set-timezone Europe/Berlin >/dev/null 2>&1; sleep 5
  [ "$(alarms)" -ge 1 ]; check "another time zone keeps it" $?
}

stop() {
  home_screen; tap "Take everything back"; tap "Quiet tip, every day"; sleep 1; [ "$(alarms)" -ge 1 ]; check "the alarm is set" $?
  sh am force-stop $app; sleep 2; measured "alarms after a force stop: $(alarms)"
  open_app; sleep 2; [ "$(alarms)" -ge 1 ]; check "the next start sets it again" $?
}

# How late it comes when the process has ended, awake and in the deepest sleep.
late() {
  for state in awake asleep; do
    home_screen; tap "Take everything back"; tap "Order update in 5 s"; due=$(( $(now_ms) + 5000 )); end_process
    [ $state = asleep ] && { sh dumpsys battery unplug >/dev/null; sh input keyevent SLEEP; sh dumpsys deviceidle force-idle >/dev/null; }
    came=; for _ in $(seq 900); do is_shown order-42 && { came=$(now_ms); break; }; sleep 1; done
    [ -n "$came" ]; check "it comes, $state" $?
    [ -n "$came" ] && measured "$state: $(( (came - due) / 1000 )) s late"
    sh dumpsys deviceidle unforce >/dev/null; sh dumpsys battery reset >/dev/null; sh input keyevent WAKEUP; sh wm dismiss-keyguard
  done
}

restart() {
  home_screen; tap "Quiet tip, every day"; tap "Work in the background"; heard "requested"; check "work was requested" $?
  on reboot; on wait-for-device; until [ "$(sh getprop sys.boot_completed | tr -d '\r')" = 1 ]; do sleep 2; done; sleep 20
  on root >/dev/null 2>&1; on wait-for-device
  [ "$(alarms)" -ge 1 ]; check "the daily one is set again after a restart" $?
  sh dumpsys jobscheduler | grep -q "$app/dev.scion.runner.ScionJobService"; check "the work is still requested" $?
  job=$(sh dumpsys jobscheduler | sed -n "s/.*JOB #u0a[0-9]*\/\([0-9]*\):.*$app.*/\1/p" | head -1)
  sh cmd jobscheduler run -f $app "$job" >/dev/null; heard "ran dev.scion.notifications"; check "it runs with no screen" $?
}

for part in $parts; do echo "--- $part"; "$part" || true; done
sh settings put global auto_time 1
echo "pictures: $out"
exit $failed
