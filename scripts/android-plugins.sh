#!/bin/bash
# The Java halves of the plugins on an Android emulator, in one go. `examples/plugin-tour` is the app: each of its sections calls one
# plugin when it opens, and writes every answer into the system's log.
#
#   scripts/android-plugins.sh <serial> [part ...]   # an emulator that is up, with API 35 or later
#
# The parts are: refused contacts calendar others storage asked. Without one, all of them. It prints a line for each check, `passed` or
# `failed`, a line `measured` for what depends on the image, and ends with 1 if one failed.
#
# `contacts` and `calendar` change what a person has on a phone. So each puts somebody there first whom a mistake would take: a
# contact of the same name and number as the one that the app makes and deletes, an event at the same hour, and one that repeats.
# What was there before has to be there afterwards, row for row. It refuses to run on anything but an emulator.
set -u
serial=${1:?usage: $0 <serial of an emulator> [part ...]}; shift
parts=${*:-refused contacts calendar others storage asked}
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
app=dev.scion.plugintour
people=content://com.android.contacts; dates=content://com.android.calendar
out=$(mktemp -d "${TMPDIR:-/tmp}/scion-plugins.XXXXXX"); failed=0
on() { adb -s "$serial" "$@"; }
# One string, as the shell of the device reads it.
sh() { on shell "$1" </dev/null | tr -d '\r'; }
# Newer images have only the second.
[[ "$(sh 'getprop ro.kernel.qemu; getprop ro.boot.qemu')" = *1* ]] || { echo "$serial is no emulator, and this writes contacts and events"; exit 2; }
[ "$(sh 'getprop ro.build.version.sdk')" -ge 35 ] || { echo "$serial is older than Android 15, which has no text of a PDF"; exit 2; }

# Root may write what a provider keeps for its own kind. An image with Play has none, and the shell may do most of it too.
on root >/dev/null 2>&1; on wait-for-device

check() { if [ "$2" = 0 ]; then echo "passed    $1"; else echo "failed    $1"; failed=1; fi; }
# What it said since it was opened last. The log is not cleared: that can fail, and then an old line would pass for a new one.
opened=0
said() { on logcat -d -v raw -s 'PluginTour:*' | tr -d '\r' | awk -v mark="=== opened $$ $opened" '$0 == mark { n = 0; on = 1; next } on { line[++n] = $0 } END { for (i = 1; i <= n; i++) print line[i] }'; }
# Whether the app said a line that begins with $1, within $2 seconds.
heard() { for _ in $(seq "${2:-15}"); do said | grep -qF -- "$1" && return 0; sleep 1; done; return 1; }
says() { heard "$1"; check "$1" $?; }
measured() { heard "$1:"; said | grep -F -- "$1:" | head -1 | sed 's/^/measured  /'; }
# With DEVICE_TOOL, the path of an `agent-device`, that opens the app and takes the pictures, so that somebody can watch.
open_app() {
  opened=$((opened + 1)); sh "am force-stop $app; log -t PluginTour '=== opened $$ $opened'"
  if [ -n "${DEVICE_TOOL:-}" ]; then "$DEVICE_TOOL" open "$app" --relaunch >/dev/null; else sh "am start -W -n $app/dev.scion.runner.ScionActivity" >/dev/null; fi
}
picture() { if [ -n "${DEVICE_TOOL:-}" ]; then "$DEVICE_TOOL" screenshot "$out/$1.png" >/dev/null; else on exec-out screencap -p >"$out/$1.png"; fi; }
may() { for one in READ_CONTACTS WRITE_CONTACTS READ_CALENDAR WRITE_CALENDAR; do sh "pm $1 $app android.permission.$one" >/dev/null 2>&1; done; }
fresh() { sh "pm clear $app" >/dev/null; may revoke; }
rows() { sh "content query --uri $1 --projection $2 ${3:+--where \"$3\"}" | sed 's/^Row: [0-9]* //' | grep '=' | sort; }
id_of() { rows "$1" _id "$2" | sed -n 's/^_id=\([0-9]*\).*/\1/p' | tail -1; }
insert() { local uri=$1; shift; sh "content insert --uri '$uri' $(printf -- '--bind %s ' "$@")" >/dev/null; }
# The same rows as before, none more and none fewer.
same() { diff "$out/$1.before" "$out/$1.after" >"$out/$1.diff"; check "everything that was in the $1 before is there, and nothing else" $?; }

refused() {
  fresh; open_app
  for line in "contacts.create_contact" "contacts.search_contacts" "contacts.list_contacts" "contacts.delete_contact (no id)" \
              "calendar.create_event" "calendar.list_events" "calendar.delete_event (no id)"; do says "$line: blocked (permission)"; done
  measured "contacts.contacts_access"; measured "calendar.calendar_access"
}

contacts() {
  fresh; may grant
  if [ -z "$(id_of "$people/raw_contacts" "sourceid='scion-keep' AND deleted=0")" ]; then
    insert "$people/raw_contacts" sourceid:s:scion-keep
    raw=$(id_of "$people/raw_contacts" "sourceid='scion-keep' AND deleted=0")
    insert "$people/data" raw_contact_id:i:"$raw" mimetype:s:vnd.android.cursor.item/name "data1:s:'Scion Probe'" data2:s:Scion data3:s:Probe
    insert "$people/data" raw_contact_id:i:"$raw" mimetype:s:vnd.android.cursor.item/phone_v2 "data1:s:'+1 555 0100'" data2:i:2
  fi
  rows "$people/contacts" _id:display_name >"$out/contacts.before"
  grep -q "display_name=Scion Probe" "$out/contacts.before"; check "somebody of the same name is there first" $?
  open_app
  says "contacts.contacts_access: passed Granted"
  says "contacts.create_contact: passed has an id: true"
  says "contacts.search_contacts: passed"
  # Both of them, so the new one was not made a part of the old one.
  [ "$(said | grep -F 'contacts.search_contacts: passed' | grep -o '+1 555 0100' | wc -l)" -eq 2 ]; check "two people of that name and number are found" $?
  says "contacts.list_contacts: passed"
  says "contacts.delete_contact: passed gone"
  says "contacts.delete_contact (again): failed (not_found)"
  says "contacts.delete_contact (no id): failed (not_found)"
  sleep 2; rows "$people/contacts" _id:display_name >"$out/contacts.after"; same contacts
}

calendar() {
  fresh; may grant
  if [ -z "$(rows "$dates/calendars" _id)" ]; then
    open_app; says "calendar.create_event: blocked (no_calendar)"
  fi
  local owner="caller_is_syncadapter=true&account_name=scion&account_type=LOCAL" mine from=1893456000000
  mine=$(id_of "$dates/calendars" "account_name='scion'")
  if [ -z "$mine" ]; then
    insert "$dates/calendars?$owner" account_name:s:scion account_type:s:LOCAL name:s:scion calendar_displayName:s:Scion \
      calendar_access_level:i:700 ownerAccount:s:scion calendar_color:i:255 visible:i:1 sync_events:i:1
    mine=$(id_of "$dates/calendars" "account_name='scion'")
    insert "$dates/events" calendar_id:i:"$mine" "title:s:'Scion keep'" dtstart:l:$from dtend:l:$((from + 3600000)) eventTimezone:s:UTC
    insert "$dates/events" calendar_id:i:"$mine" "title:s:'Scion weekly'" dtstart:l:$from duration:s:PT30M "rrule:s:'FREQ=WEEKLY;COUNT=5'" eventTimezone:s:UTC
  fi
  rows "$dates/events" _id:title:rrule:deleted >"$out/calendar.before"
  [ "$(grep -c "title=Scion \(keep\|weekly\)" "$out/calendar.before")" -eq 2 ]; check "two events are there first, and one of them repeats" $?
  open_app
  says "calendar.calendar_access: passed Granted"
  says "calendar.create_event: passed has an id: true"
  heard "calendar.list_events: passed"; said | grep -F "calendar.list_events: passed" | grep "Scion probe" | grep "$from" | grep -q "Here"
  check "the event is found with its title, its time and its place" $?
  says "calendar.delete_event: passed gone"
  says "calendar.delete_event (again): failed (not_found)"
  says "calendar.delete_event (no id): failed (not_found)"
  says "calendar.create_event (backwards): failed (calendar)"
  says "calendar.delete_event (repeats): unsupported (repeats)"
  sleep 2; rows "$dates/events" _id:title:rrule:deleted >"$out/calendar.after"; same calendar
}

others() {
  open_app
  for line in "pdf-kit.page_count: passed 2" "pdf-kit.page_text: passed Second page" "pdf-kit.render_page: passed 306 x 396, png=true" \
              "pdf-kit.watch_document: passed page 1 of 2" "pdf-kit.page_text (page 9): failed (no_page)" "image-editor.crop: passed 300 x 200" \
              "image-editor.crop (outside): failed (outside)" "image-editor.resize: passed 320 x 200" "image-editor.rotate: passed 200 x 320" \
              "image-editor.apply_filter grayscale: passed 320 x 200" "image-editor.apply_filter sepia: passed 320 x 200" \
              "image-editor.apply_filter invert: passed 320 x 200" "image-editor.apply_filter vintage: unsupported (no_filter)"; do says "$line"; done
  # An image can be without a speech engine, and one without Play has no store.
  for call in text-to-speech.voices text-to-speech.speak "text-to-speech.speak (a voice that is not there)" "text-to-speech.speak (stopped)" \
              "rating-prompt.open_store_page (no number)" vision-ocr.linked apple-mapkit.linked; do measured "$call"; done
  picture others
}

# The value has to outlive the process, or it was only in memory, and the phone's disk may not have it in words.
storage() {
  fresh; open_app; says "secure-storage.get (from the last start): passed nothing"
  says "secure-storage.set: passed written"; says "secure-storage.get: passed the secret"; says "secure-storage.delete: passed gone"
  says "secure-storage.get (deleted): passed nothing"; says "secure-storage.set (no base64): failed"
  open_app; says "secure-storage.get (from the last start): passed the secret"
  # The secret is "a secret of the tour". Both forms of it are looked for, in everything that the app has on the disk. The same search has to
  # find the vault, or it found no secret because it did not look.
  sh "run-as $app sh -c 'grep -rlE \"secret of the tour|YSBzZWNyZXQgb2Yg\" . 2>/dev/null'" >"$out/storage.found"
  sh "run-as $app sh -c 'grep -rlE \"<map|no such words\" . 2>/dev/null'" >"$out/storage.files"
  grep -q shared_prefs/scion_secure.xml "$out/storage.files"; check "the vault is on the disk, and the search sees it" $?
  [ ! -s "$out/storage.found" ]; check "the secret is nowhere on the disk in words" $?
}

# The middle of the first thing on the screen that has $1 in it.
where() {
  sh 'uiautomator dump /sdcard/scion.xml >/dev/null 2>&1; cat /sdcard/scion.xml' | tr '>' '\n' | grep -iF -- "$1" | head -1 |
    sed -n 's/.*bounds="\[\([0-9]*\),\([0-9]*\)\]\[\([0-9]*\),\([0-9]*\)\]".*/\1 \2 \3 \4/p' | awk '{print int(($1+$3)/2), int(($2+$4)/2)}'
}
# Taps it, after going down the screen to it.
tap() {
  local at size wide high; size=$(sh 'wm size' | sed -n 's/.*: \([0-9]*\)x\([0-9]*\).*/\1 \2/p' | tail -1); read -r wide high <<<"$size"
  for _ in $(seq 25); do
    at=$(where "$1"); [ -n "$at" ] && { sh "input tap $at"; sleep 1; return 0; }
    sh "input swipe $((wide / 2)) $((high * 7 / 10)) $((wide / 2)) $((high * 4 / 10)) 400"; sleep 1
  done
  echo "not on the screen: $1"; return 1
}
answer() { for _ in $(seq 10); do at=$(where "$1"); [ -n "$at" ] && { sh "input tap $at"; return 0; }; sleep 1; done; echo "the system did not ask"; return 1; }

# What the system asks and what a person says to it. Nobody is asked for the two before a button is pressed.
asked() {
  fresh; open_app; tap "Ask for the contacts"; answer permission_deny_button; heard "contacts.request_contacts: passed"; r=$?
  said | grep -F "contacts.request_contacts:" | sed 's/^/measured  /'; check "the app hears of a no" $r
  fresh; open_app; tap "Ask for the contacts"; answer permission_allow_button; says "contacts.request_contacts: passed Granted"
  tap "Pick a contact"; says "contacts.pick_contact: unsupported"
  tap "Ask for the calendar"; answer permission_allow_button; says "calendar.request_calendar: passed Granted"
  tap "Sign in with a passkey"; measured "passkeys.authenticate (no challenge)"; measured "passkeys.authenticate"
  # Only what the system laid over the app. Without that, Back would leave it.
  sh 'dumpsys window' | grep mCurrentFocus | grep -q "$app/" || sh 'input keyevent BACK'; tap "Ask for a rating"; measured "rating-prompt.request_review"
  picture asked
}

cd "$root" || exit 2
export ANDROID_SERIAL=$serial
# With `--dir`: the name of the app, its plugins and its locked libraries are in its own directory.
# With APK, a package that was built before is installed and nothing is compiled.
if [ -n "${APK:-}" ]; then on install -r "$APK" || exit 2
else cargo run -q -p scion-cli --bin scion -- dev --once --platform android --dir examples/plugin-tour --package plugin-tour || exit 2; fi
[ -n "$(sh "pm path $app")" ] || { echo "$app was not installed on $serial"; exit 2; }
for part in $parts; do
  echo "--- $part"; "$part" || true; said >"$out/$part.log"
  on logcat -d -b crash | grep -q "$app"; [ $? != 0 ]; check "nothing crashed" $?; on logcat -b crash -c
done
echo "what the app said, and pictures: $out"
exit $failed
