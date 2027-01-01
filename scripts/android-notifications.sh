#!/bin/bash
# Notifications on an Android emulator, in one go: whose phone it is, transfers, shown, tapped cold, warm and behind a sign-in,
# answered from the shade with the app closed, kept over a restart, a force stop and a clock that is set, and out of the reach
# of other apps. `examples/notifications` is the app, and it writes down what it was told.
#
#   scripts/android-notifications.sh <serial> [part ...]   # an emulator that is up, with API 33 or later, without Play
#
# The parts are: whose transfers many closed answers strangers shared accounts reminders clock stop taps restart late. Without
# one, all of them. It prints one line for each check, `passed` or `failed`, a line `measured` for what only a system can say, and
# ends with 1 if one failed. A screenshot of each step is in the folder that it names at the end. The taps are made in the shade
# itself, by what is written there. The clock is set, so the image has to allow `adb root`.
#
# **Nothing passes that was not looked at.** Each read says whether it could read (`blind`), and a check after one that could not
# has failed, whatever it was about. What must not be there is looked for in a place where something else was just found.
# `crates/scion-cli/tests/android_notifications_script.rs` runs this with an `adb` that answers nothing.
#
# For `transfers` and `closed` it is a server on this computer, over https, with a certificate that is made for the run. The
# emulator trusts it until it is restarted. Nothing leaves the computer.
set -u
serial=${1:?usage: $0 <serial of an emulator> [part ...]}; shift
all="whose transfers many closed answers strangers shared accounts reminders clock stop taps restart late"
parts=${*:-$all}
for part in $parts; do [[ " $all " = *" $part "* ]] || { echo "there is no part $part: $all"; exit 2; }; done
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
app=dev.scion.notifications; activity=$app/dev.scion.runner.ScionActivity
out=$(mktemp -d "${TMPDIR:-/tmp}/scion-notifications.XXXXXX"); failed=0; checks=0
on() { adb -s "$serial" "$@"; }
# One string, as the shell of the device reads it.
sh() { on shell "$1" </dev/null | tr -d '\r'; }
# The same as any app may do it: the root of this script would be let in everywhere.
stranger() { sh "su 2000 sh -c '$1' 2>&1"; }

# --- What could be read, and what not ---

# A read that failed leaves a file until the same kind of read works again, or a check has told it. Files, because most reads
# happen in a subshell.
blind() { echo "$2" >"$out/blind.$1"; }
sighted() { rm -f "$out/blind.$1"; }
check() {
  checks=$((checks + 1)); local result=$2 why=
  for file in "$out"/blind.*; do [ -e "$file" ] && { why="$why; $(cat "$file")"; rm -f "$file"; result=1; }; done
  if [ "$result" = 0 ]; then echo "passed    $1"; else echo "failed    $1${why:+ (nothing was looked at${why})}"; failed=$((failed + 1)); fi
}
measured() {
  local why=; for file in "$out"/blind.*; do [ -e "$file" ] && { why="$(cat "$file")"; rm -f "$file"; }; done
  if [ -n "$why" ] || [ -z "$2" ]; then checks=$((checks + 1)); failed=$((failed + 1)); echo "failed    $1 was not measured: ${why:-there was no answer}"; else echo "measured  $1: $2"; fi
}
is_number() { [[ "$1" =~ ^-?[0-9]+$ ]]; }

# --- The screen ---

shot() { on exec-out screencap -p >"$out/$1.png"; }
screen() {
  local seen; seen=$(sh 'rm -f /sdcard/scion.xml; uiautomator dump /sdcard/scion.xml >/dev/null 2>&1; cat /sdcard/scion.xml')
  if [[ "$seen" = *"<hierarchy"*"<node"* ]]; then sighted screen; else blind screen "the screen could not be read"; fi
  printf '%s' "$seen" | tr '>' '\n'
}
# The middle of the first thing on the screen whose text, description or resource id has $1 in it.
where() {
  screen | grep -iF -- "$1" | head -1 |
    sed -n 's/.*bounds="\[\([0-9]*\),\([0-9]*\)\]\[\([0-9]*\),\([0-9]*\)\]".*/\1 \2 \3 \4/p' | awk '{print int(($1+$3)/2), int(($2+$4)/2)}'
}
# Taps it, after going through the page to it. One that is not there fails the check that follows: it would be about nothing.
tap() {
  local turn at
  for turn in 1 2 3 4 5 6 7 8 9; do
    at=$(where "$1"); [ -n "$at" ] && { sighted tap; sh "input tap $at"; sleep 1; return 0; }
    # Down the page, and then up again.
    case $turn in 1|2) ;; 3|4|5) sh 'input swipe 300 1500 300 700 300';; *) sh 'input swipe 300 700 300 1500 300';; esac; sleep 1
  done
  blind tap "\"$1\" was not there to be tapped"; return 1
}
sees() { local _; for _ in 1 2 3 4 5 6 7 8 9 10; do [ -n "$(where "$1")" ] && return 0; sleep 1; done; return 1; }
# That something is not on the screen says something only if what is there was read, and is the app: $2 is there.
sees_no() { sees "$2" || { blind control "\"$2\" was not there either"; return 1; }; [ -z "$(where "$1")" ]; }

# --- What the app wrote down ---

# It writes a file. Without its count of the starts it is not that file.
notes() {
  local said; said=$(sh "run-as $app cat files/scion-kv.json 2>/dev/null")
  if [[ "$said" = *'"starts":'* ]]; then sighted notes; else blind notes "what the app wrote down could not be read"; fi
  printf '%s' "$said"
}
starts() { notes | grep -o '"starts":[0-9]*' | grep -o '[0-9]*$'; }
times() { notes | grep -oF -- "$1" | grep -c .; }
# What was heard before this is no answer to what comes now.
mark() { notes >"$out/before"; }
# Whether the app has written $1 once more than it had at the mark, within $2 seconds.
heard() {
  local before _; before=$(grep -oF -- "$1" "$out/before" | grep -c .)
  for _ in $(seq "${2:-10}"); do [ "$(times "$1")" -gt "$before" ] && return 0; sleep 1; done; return 1
}

# --- The system ---

# `echo` at the end says that the whole of it came.
dump() {
  local said; said=$(sh "$2; echo; echo END"); if [[ "$said" = *END ]] && [ ${#said} -gt 200 ]; then sighted "$1"; else blind "$1" "\"$2\" gave nothing"; fi
  printf '%s\n' "$said"
}
pid() {
  local said; said=$(sh "pidof $app; echo END"); if [[ "$said" = *END ]]; then sighted pid; else blind pid "whether the app runs could not be read"; fi
  printf '%s' "$said" | grep -o '^[0-9]*' | head -1
}
in_front() { dump front 'dumpsys activity activities' | grep -m1 'ResumedActivity' | grep -q "$app/"; }
open_app() { sh "monkey -p $app -c android.intent.category.LAUNCHER 1 >/dev/null 2>&1"; sleep 3; in_front || blind open "the app did not come to the front"; }
home_screen() { open_app; sh 'input keyevent BACK'; sleep 1; open_app; mark; }
shade() { sh 'cmd statusbar expand-notifications'; sleep 1; }
end_process() {
  local _; for _ in 1 2 3 4 5; do sh 'input keyevent HOME'; sleep 1; sh "am kill $app"; sleep 1; [ -z "$(pid)" ] && { sighted process; return 0; }; done
  blind process "the process of the app did not end"; return 1
}
# The alarms of notifications that wait to be due.
alarms() { dump alarm 'dumpsys alarm' | grep -c 'tag=\*walarm\*:dev.scion.notification.DUE'; }
is_shown() { dump shown 'dumpsys notification --noredact' | grep 'NotificationRecord(' | grep "pkg=$app" | grep -q "tag=$1 "; }
answer() { tap "$1" || return; sleep 1; sh "input text $2"; sleep 1; if [ -n "$(where Send)" ]; then tap Send; else sh 'input keyevent ENTER'; fi; }
now_ms() { local at; at=$(sh 'date +%s%3N'); is_number "$at" || { blind time "the time could not be read"; at=0; }; echo "$at"; }
set_clock() {  # hhmm[.ss], today
  local day; day=$(sh 'date +%m%d%Y'); sh "date ${day:0:4}${1%.*}${day:4:4}.${1#*.} >/dev/null; am broadcast -a android.intent.action.TIME_SET >/dev/null 2>&1"
  [ "$(sh 'date +%H%M')" = "${1%.*}" ] || blind clock "the clock could not be set to $1"; sleep 3
}
# The zone goes with a broadcast of its own.
set_zone() { sh "cmd alarm set-timezone $1 >/dev/null 2>&1"; sleep 2; [ "$(sh 'getprop persist.sys.timezone')" = "$1" ] || blind zone "the time zone could not be set to $1"; }

cd "$root" || exit 2
# Newer images have only the second.
[[ "$(sh 'getprop ro.kernel.qemu; getprop ro.boot.qemu')" = *1* ]] || { echo "$serial is no emulator, and this restarts it"; exit 2; }
on root >/dev/null 2>&1; on wait-for-device
[ "$(sh 'id -u')" = 0 ] || { echo "adb is not root on $serial, and the clock cannot be set: take an image without Play"; exit 2; }
export ANDROID_SERIAL=$serial
# With `--dir`: the name of the app and its modules are in its own directory.
cargo run -q -p scion-cli --bin scion -- dev --once --platform android --dir examples/notifications --package notifications || exit 2
[ -n "$(sh "pm path $app")" ] || { echo "$app was not installed on $serial"; exit 2; }
sh 'settings put global auto_time 0; settings put global auto_time_zone 0'
sh "pm clear $app >/dev/null"; open_app; mark
tap "Allow notifications"; tap permission_allow_button; heard "allow: Authorized"; check "the user's answer comes back" $?

# A crash that this script makes, so that the place where crashes are looked for is one where they are found.
crashes() { dump crash 'logcat -d -b crash; dumpsys dropbox data_app_crash' | grep -cE "Process: $app|>>> $app"; }
sh "am crash $app"; sleep 2; known=$(crashes); [ "$known" -ge 1 ]; check "a crash of the app would be seen" $?
no_crash() { local now; now=$(crashes); [ "$now" -eq "$known" ]; check "nothing crashed" $?; known=$now; }

# Whose phone it is: over a sign-out, and after a start by the icon, where what runs first had no files once.
whose() {
  home_screen; tap "Sign out"; sleep 2; tap "I am Mia"; sees "Pushes are for mia"; check "Mia signs in" $?
  tap "Sign out"; sleep 2; tap "I am Ben"; sees "Pushes are for ben"; check "she leaves, and Ben signs in" $?
  end_process; before=$(starts); open_app; after=$(starts)
  is_number "$before" && [ "$after" = $((before + 1)) ]; check "what runs before the app finds its files, by the icon ($before, $after)" $?
  sees "Pushes are for ben"; r=$?; shot whose; check "and it is still Ben's phone" $r
  end_process; mark; stranger "am start -n $activity --es link notifications://orders/8 --es scion_for ben" >/dev/null; sees "Order 8"; check "a push for Ben opens its order" $?
  end_process; mark; stranger "am start -n $activity --es link notifications://orders/7 --es scion_for mia" >/dev/null
  heard "dropped a push for mia"; check "one for Mia is dropped" $?
  sees_no "Order 7" "Notifications"; check "and opens nothing" $?
}

# The job of the system's that moves the transfer of the app that began last.
job_of() { dump jobs 'dumpsys jobscheduler' | sed -n "s/.*JOB [^ ]*#u0a[0-9]*\/\([0-9]*\):.*$app\/dev.scion.runner.ScionTransfers.*/\1/p" | tail -1; }
now_job() {
  local job; job=$(job_of); is_number "$job" || { blind job "the system has no job for the transfer"; return 1; }
  sh "cmd jobscheduler run -f $app $job >/dev/null 2>&1"
}
stop_job() { local job; job=$(job_of); is_number "$job" && sh "cmd jobscheduler timeout $app $job >/dev/null 2>&1"; }
served() {
  kill -0 "$server" 2>/dev/null && [ -s "$out/server.log" ] || blind server "the server of this run is gone"; grep -c "^$1 " "$out/server.log"
}
waits_for() { local _; for _ in $(seq "${3:-20}"); do [ "$(served "$1")" -ge "$2" ] && return 0; sleep 1; done; return 1; }
transfers() {
  serve || return
  home_screen; tap "Send my order"; now_job; waits_for "POST /order" 1; check "the server has the order" $?
  # It has everything, and does not answer. The system takes the job back, and then the process ends.
  stop_job; sleep 2; sh "kill -9 $(pid)"; sleep 2; open_app; now_job; sleep 5; sighted job; job=$(job_of)
  heard "transfer order: Inconclusive" 40; r=$?; shot order; check "the app hears that nobody knows" $r
  sleep 5; [ "$(served "POST /order")" = 1 ]; check "and the server got it once" $?
  [ -n "$job" ] && [ -z "$(job_of)" ] || [ -z "$job" ]; check "no job is left to send it again" $?
  home_screen; tap "Send my film"; begun=0
  while [ $begun -lt 9 ] && [ "$(times "transfer film")" -le "$(grep -oF 'transfer film' "$out/before" | grep -c .)" ]; do
    now_job || break; waits_for "PUT /film" $((begun + 1)) 15 || break; begun=$((begun + 1)); stop_job; sleep 2
  done
  heard "transfer film: Inconclusive" 20; check "an upload that no job is long enough for has an end" $?
  measured "how often it was begun" "$begun"
}

# More than iOS keeps, and far fewer than the 500 that Android ends an app over.
many() {
  home_screen; tap "Take everything back"; mark; tap "Seventy reminders"; heard "64 wait, and then" 40; check "the 65th is refused in words" $?
  count=$(alarms); [ "$count" -ge 60 ]; check "the others have their alarms ($count)" $?
  sh "am force-stop $app"; sleep 2; measured "alarms after a force stop" "$(alarms)"
  open_app; sees "Seventy reminders"; check "the next start is one" $?
  count=$(alarms); [ "$count" -ge 60 ]; check "and sets them again ($count)" $?
  tap "Take everything back"; sleep 1; count=$(alarms); [ "$count" = 0 ]; check "all of them can be taken back ($count)" $?
}

message() { home_screen; tap "Message in 5 s"; end_process; mark; sleep 8; shade; }

# From an answer to a transfer to a notification, and no screen in between.
closed() {
  serve || return
  message; answer "Reply" map; sleep 2; now_job
  heard "transfer map: 200 with a file" 40; check "an answer starts a download, with the app closed" $?
  is_shown map; r=$?; shade; shot closed-map; check "and its end shows a notification" $r
  in_front; [ $? != 0 ]; check "with no screen of the app" $?
}

answers() {
  message; answer "Reply" OnMyWay
  heard 'button answer: chat-7 with \"OnMyWay\"'; r=$?; shot reply; check "a typed answer reaches the app with no screen" $r
  # What the system is: with 0x10000000 it is a foreground broadcast, which has ten seconds.
  measured "the button's broadcast" "$(dump sent 'dumpsys activity broadcasts' | grep -m1 -A3 'dev.scion.notification.BUTTON' | grep -o 'flg=0x[0-9a-f]*' | head -1)"
  message; answer "Reply in the app" AtSix
  heard 'button write: chat-7 with \"AtSix\"'; r=$?; shot reply-open; check "the text of a button that opens the app is there" $r
  # A handler of twelve seconds. The system waits for less, and must not call the app unresponsive.
  message; answer "Reply" slowOne; heard "began with chat-7"; check "a slow handler begins" $?
  heard 'button answer: chat-7 with \"slowOne\"' 20; check "and comes to its end" $?
  # The same buffer has the start of the process, or it is not the one.
  events=$(dump events 'logcat -d -b events'); grep -q "am_proc_start.*$app" <<<"$events" || blind events "the events have no start of the app"
  ! grep am_anr <<<"$events" | grep -q $app; check "and the system has not called the app unresponsive" $?
  # The process ends in the middle, as the system may do from then on.
  message; answer "Reply" slowTwo; heard "began with chat-7" && sleep 2; running=$(pid); is_number "$running" || blind process "the handler was not at work"
  sh "kill -9 ${running:-0}"; start=$(now_ms); heard 'button answer: chat-7 with \"slowTwo\", given again' 240; r=$?
  check "an answer is given again after the process ended, with nobody opening the app" $r
  [ $r = 0 ] && measured "seconds from there to its end" "$(( ($(now_ms) - start) / 1000 ))"
}

# Another app knows every name, and not the secret of the install.
strangers() {
  home_screen
  stranger "am start -n $activity --es scion.notification_id chat-7 --es scion.button answer --es scion.payload {} --es scion.secret 00000000000000000000000000000000 --es link notifications://orders/7" >/dev/null
  sees "Order 7"; check "a stranger may say where to go" $?
  sleep 3; ! heard "chat-7" 3; check "and presses no button and taps no notification" $?
  said=$(stranger "am broadcast -n $app/dev.scion.runner.ScionNotificationReceiver -a dev.scion.notification.BUTTON --es scion.button answer"; dump log 'logcat -d -t 400')
  grep -qiE "not exported|Permission Denial.*ScionNotificationReceiver" <<<"$said"; check "the system lets no stranger to the receiver" $?
}

shared() {
  share="am start -a android.intent.action.SEND -n $activity"
  home_screen; stranger "$share -t text/plain --es android.intent.extra.TEXT https://example.com/parcel" >/dev/null
  heard "something was shared"; check "the app hears of what was shared" $?
  tap "What was shared with me"; heard "https://example.com/parcel 0 files"; check "and has it" $?
  # A path that this app can read and the sender cannot. With a text beside it, which shows that the rest was taken.
  mark; stranger "$share -t image/png --es android.intent.extra.TEXT beside --eu android.intent.extra.STREAM file:///data/data/$app/files/scion-kv.json" >/dev/null
  heard "something was shared"; check "a stranger names a file of the app's own" $?
  tap "What was shared with me"; heard "beside - 0 files"; check "and only the text beside it is taken" $?
}

# Somebody signs out with a reminder that waits and a notification that is shown.
accounts() {
  home_screen; tap "Quiet tip, every day"; tap "Order update in 5 s"; sleep 6; is_shown order-42; check "an order is shown" $?
  count=$(alarms); [ "$count" -ge 1 ]; check "and a reminder waits ($count)" $?
  tap "Sign out"; sleep 2; sees "A notification that you tap now"; check "the app starts over at the sign-in" $?
  ! is_shown order-42; check "nothing of the last person is shown" $?
  count=$(alarms); [ "$count" = 0 ]; check "and nothing waits ($count)" $?
  end_process; open_app; sees "A notification that you tap now"; check "nor after the next start" $?
  tap "I am Ben"; sees "Order update in 5 s"; r=$?; shot next; check "the next one begins at the first screen" $r
}

reminders() {
  home_screen; tap "Take everything back"; mark; tap "Quiet tip, every day"; heard "waiting: tip"; check "a daily reminder waits" $?
  end_process; set_clock 0829.50; sleep 45; is_shown tip; check "it comes at its time" $?
  mark; shade; tap "Thanks"; heard "button thanks: tip"; r=$?; shot thanks; check "its button is heard" $r
  ! is_shown tip; check "and takes it away" $?
  count=$(alarms); [ "$count" -ge 1 ]; check "it comes again tomorrow ($count)" $?
}

clock() {
  home_screen; tap "Take everything back"; set_clock 0700.00; home_screen; tap "Quiet tip, every day"; heard "waiting: tip"; end_process
  ! is_shown tip; check "at seven it is not there" $?
  # Past it, in one step: it is due at that moment.
  set_clock 0900.00; sleep 5; is_shown tip; check "what a set clock went past is shown" $?
  count=$(alarms); [ "$count" -ge 1 ]; check "and is set for the next day ($count)" $?
  set_zone Asia/Tokyo; home_screen; tap "Take everything back"; tap "Quiet tip, every day"; end_process
  first=$(next_alarm); set_zone Europe/Berlin; sleep 5; second=$(next_alarm)
  is_number "$first" && is_number "$second" && [ "$first" != "$second" ]; check "half past eight is another moment in another time zone ($first, $second)" $?
}
# When the first of the app's alarms goes off, in milliseconds since 1970.
next_alarm() { dump alarm 'dumpsys alarm' | grep -B2 -A6 'dev.scion.notification.DUE' | grep -oE '(origWhen|when)=[0-9]{12,}' | grep -oE '[0-9]+' | sort -n | head -1; }

stop() {
  home_screen; tap "Take everything back"; tap "Quiet tip, every day"; sleep 1; count=$(alarms); [ "$count" -ge 1 ]; check "the alarm is set ($count)" $?
  sh "am force-stop $app"; sleep 2; count=$(alarms); measured "alarms after a force stop" "$count"
  open_app; sleep 2; count=$(alarms); [ "$count" -ge 1 ]; check "the next start sets it again ($count)" $?
}

taps() {
  home_screen; tap "Sign out"; sleep 2; tap "I am Mia"
  home_screen; tap "Order update in 5 s"; sleep 6; shade; sees "Your order is on its way"; r=$?; shot shown; check "shown while the app is open" $r
  tap "Your order is on its way"; sees "Order 42"; r=$?; shot warm; check "a tap opens the order, warm" $r
  home_screen; tap "Order update in 5 s"; end_process; check "the process has ended" $?
  sleep 8; shade; sees "Your order is on its way"; r=$?; shot closed; check "it comes with the app closed" $r
  tap "Your order is on its way"; sees "Order 42"; r=$?; shot cold; check "a tap opens the order, cold" $r
  home_screen; tap "Order update in 5 s"; tap "My sign-in has run out"; end_process; sleep 8; shade
  tap "Your order is on its way"; sees "A notification that you tap now"; r=$?; shot gate; check "a tap waits behind the sign-in" $r
  tap "I am Mia"; sees "Order 42"; r=$?; shot behind; check "and opens the order after it" $r
}

restart() {
  home_screen; tap "Quiet tip, every day"; tap "Work in the background"; heard "requested"; check "work was requested" $?
  sh 'echo before >/data/local/tmp/scion-restart; setprop debug.scion.restart before'; on reboot; on wait-for-device
  for _ in $(seq 150); do [ "$(sh 'getprop sys.boot_completed')" = 1 ] && break; sleep 2; done; sleep 20
  on root >/dev/null 2>&1; on wait-for-device
  # A property is gone after a restart, and a file is not.
  [ "$(sh 'cat /data/local/tmp/scion-restart; getprop debug.scion.restart')" = before ]; check "the emulator was restarted" $?
  count=$(alarms); [ "$count" -ge 1 ]; check "the daily one is set again after a restart ($count)" $?
  job=$(dump jobs 'dumpsys jobscheduler' | sed -n "s/.*JOB [^ ]*#u0a[0-9]*\/\([0-9]*\):.*$app\/dev.scion.runner.ScionJobService.*/\1/p" | head -1)
  is_number "$job"; check "the work is still requested" $?
  mark; sh "cmd jobscheduler run -f $app ${job:-0} >/dev/null"; heard "ran dev.scion.notifications"; check "it runs with no screen" $?
}

# How late it comes when the process has ended, awake and in the deepest sleep.
late() {
  for state in awake asleep; do
    home_screen; tap "Take everything back"; tap "Order update in 5 s"; due=$(( $(now_ms) + 5000 )); end_process
    [ $state = asleep ] && { sh 'dumpsys battery unplug; input keyevent SLEEP; dumpsys deviceidle force-idle' >/dev/null; [ "$(sh 'dumpsys deviceidle get deep')" = IDLE ] || blind idle "the emulator did not fall asleep"; }
    came=; for _ in $(seq 900); do is_shown order-42 && { came=$(now_ms); break; }; ls "$out"/blind.* >/dev/null 2>&1 && break; sleep 1; done
    [ -n "$came" ]; check "it comes, $state" $?
    [ -n "$came" ] && measured "seconds late, $state" "$(( (came - due) / 1000 ))"
    sh 'dumpsys deviceidle unforce; dumpsys battery reset; input keyevent WAKEUP; wm dismiss-keyguard' >/dev/null
  done
}

# The server, and the emulator's trust in it. Every app that starts from then on finds the certificate among the system's.
server=
serve() {
  [ -n "$server" ] && return 0
  openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj "/CN=localhost" -addext "subjectAltName=DNS:localhost" \
    -addext "basicConstraints=critical,CA:TRUE" -keyout "$out/key.pem" -out "$out/cert.pem" 2>/dev/null || { check "a certificate" 1; return 1; }
  : >"$out/server.log"; python3 - "$out" <<'PY' &
import http.server, ssl, sys, time
out = sys.argv[1]
class It(http.server.BaseHTTPRequestHandler):
    def note(self): open(out + "/server.log", "a").write(self.command + " " + self.path + " \n")
    def take(self, slowly):
        left = int(self.headers.get("Content-Length", 0))
        while left > 0:
            got = self.rfile.read(min(left, 65536))
            if not got: return
            left -= len(got)
            if slowly: time.sleep(0.5)
    def do_POST(self):
        self.take(False); self.note(); time.sleep(600)   # it has the order, and never says so
    def do_PUT(self):
        self.note(); self.take(True); self.send_response(201); self.end_headers()
    def do_GET(self):
        self.note(); self.send_response(200); self.send_header("ETag", '"one"'); self.send_header("Content-Length", "300000"); self.end_headers()
        self.wfile.write(b"m" * 300000)
    def log_message(self, *a): pass
server = http.server.ThreadingHTTPServer(("127.0.0.1", 8443), It)
context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); context.load_cert_chain(out + "/cert.pem", out + "/key.pem")
server.socket = context.wrap_socket(server.socket, server_side=True); server.serve_forever()
PY
  server=$!; trap 'kill $server 2>/dev/null' EXIT; sleep 2
  on reverse tcp:8443 tcp:8443 >/dev/null
  name=$(openssl x509 -subject_hash_old -noout -in "$out/cert.pem").0; on push "$out/cert.pem" "/data/local/tmp/$name" >/dev/null 2>&1
  # The folder is read only. A copy of it in memory takes its place, for the processes that apps are made from.
  cat >"$out/trust.sh" <<SH
set -e
for from in /apex/com.android.conscrypt/cacerts /system/etc/security/cacerts; do
  [ -d \$from ] || continue
  rm -rf /data/local/tmp/ca; mkdir /data/local/tmp/ca; cp \$from/* /data/local/tmp/ca/; cp /data/local/tmp/$name /data/local/tmp/ca/
  mount -t tmpfs tmpfs /system/etc/security/cacerts; cp /data/local/tmp/ca/* /system/etc/security/cacerts/
  chmod 644 /system/etc/security/cacerts/*; chcon u:object_r:system_security_cacerts_file:s0 /system/etc/security/cacerts/*
  break
done
if [ -d /apex/com.android.conscrypt/cacerts ]; then
  for of in 1 \$(pidof zygote64) \$(pidof zygote); do
    nsenter --mount=/proc/\$of/ns/mnt -- /bin/mount --bind /system/etc/security/cacerts /apex/com.android.conscrypt/cacerts
  done
fi
echo TRUSTED
SH
  on push "$out/trust.sh" /data/local/tmp/trust.sh >/dev/null 2>&1
  [ "$(sh 'sh /data/local/tmp/trust.sh 2>&1 | tail -1')" = TRUSTED ]; r=$?; check "the emulator trusts the server of this run" $r
  sh "am force-stop $app"; return $r
}

for part in $parts; do
  echo "--- $part"; had=$checks; "$part"
  [ "$checks" -gt "$had" ] || check "the part $part looked at something" 1
  no_crash
done
sh 'settings put global auto_time 1; settings put global auto_time_zone 1'
echo "$checks checks, $failed failed; pictures: $out"
[ "$failed" = 0 ]
