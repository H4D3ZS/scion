#!/bin/bash
# What two fingers, a long press and a swipe back do on an Android emulator, in one go. The pages are those of
# `crates/scion-cli/tests/fixtures/gestures`.
#
#   scripts/android-gestures.sh <serial>       # an emulator that is up, with API 34 or later and an image that allows `adb root`
#
# It prints `passed` or `failed` for what can be read off the screen, and `look` with the name of a picture for what has to
# be seen. It ends with 1 if something failed. The pictures are in the folder that it names at the end. `adb shell input` has
# one finger only, so a pinch is written to the touch screen itself.
set -u
serial=${1:?usage: $0 <serial of an emulator>}
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
app=dev.scion.gestures
out=$(mktemp -d "${TMPDIR:-/tmp}/scion-gestures.XXXXXX"); failed=0
on() { adb -s "$serial" "$@"; }
sh() { on shell "$@"; }
case "$(sh getprop ro.kernel.qemu | tr -d '\r')" in 1) ;; *) echo "$serial is no emulator, and this changes its settings"; exit 2;; esac
api=$(sh getprop ro.build.version.sdk | tr -d '\r')
[ "$api" -ge 34 ] || { echo "API $api has no back gesture that an app can follow: 34 or later"; exit 2; }

shot() { on exec-out screencap -p > "$out/$1.png"; }
check() { if [ "$2" = 0 ]; then echo "passed  $1"; else echo "failed  $1"; failed=1; fi; }
look() { shot "$1"; echo "look    $1.png: $2"; }
dump() { sh uiautomator dump /sdcard/scion.xml >/dev/null 2>&1; sh cat /sdcard/scion.xml | tr '>' '\n'; }
# The bounds of the first thing on the screen whose text, description or resource id has $1 in it: left top right bottom.
bounds() {
  dump | grep -F -- "$1" | head -1 | sed -n 's/.*bounds="\[\([0-9-]*\),\([0-9-]*\)\]\[\([0-9-]*\),\([0-9-]*\)\]".*/\1 \2 \3 \4/p'
}
where() { bounds "$1" | awk 'NF == 4 {print int(($1+$3)/2), int(($2+$4)/2)}'; }
sees() { for _ in 1 2 3 4 5 6 7 8 9 10; do [ -n "$(where "$1")" ] && return 0; sleep 1; done; return 1; }
tap() {
  for _ in 1 2 3 4 5 6 7 8 9 10; do at=$(where "$1"); [ -n "$at" ] && { sh input tap $at; return 0; }; sleep 1; done
  echo "        nothing on the screen says: $1"; return 1
}
page() { sh am force-stop $app; sh monkey -p $app -c android.intent.category.LAUNCHER 1 >/dev/null 2>&1; sleep 3; tap "$1"; sleep 1; }

size=$(sh wm size | tr -d '\r' | tail -1 | sed 's/.*: //'); width=${size%x*}; height=${size#*x}

# pinch <x> <y> <from> <to>: two fingers side by side around a point, each that many pixels from it. The last step stays
# down until `lift`, so that a picture can be taken meanwhile.
touch=$(on root >/dev/null 2>&1; on wait-for-device; sh getevent -pl | tr -d '\r' | awk '
  /^add device/ {device=$NF} /ABS_MT_POSITION_X/ {x[device]=$0} /ABS_MT_POSITION_Y/ {if (device in x) {print device; exit}}')
most() { sh getevent -pl "$touch" | tr -d '\r' | sed -n "s/.*$1 .*max \([0-9]*\),.*/\1/p" | head -1; }
if [ -n "$touch" ] && sh test -w "$touch"; then max_x=$(most ABS_MT_POSITION_X); max_y=$(most ABS_MT_POSITION_Y); else touch=; fi
pinch() {
  python3 -I - "$touch" "$width" "$height" "$max_x" "$max_y" "$@" > "$out/pinch.sh" <<'P'
import sys
device, (width, height, most_x, most_y, x, y, start, end) = sys.argv[1], map(int, sys.argv[2:])
event = lambda kind, code, value: print(f"sendevent {device} {kind} {code} {value}")
def finger(slot, at):
    event(3, 47, slot)
    if step == 0:
        event(3, 57, 100 + slot)
    event(3, 53, at * most_x // width)
    event(3, 54, y * most_y // height)
for step in range(13):
    apart = start + (end - start) * step // 12
    finger(0, x - apart)
    finger(1, x + apart)
    if step == 0:
        event(1, 330, 1)
    event(0, 0, 0)
P
  on push "$out/pinch.sh" /data/local/tmp/scion-pinch.sh >/dev/null; sh sh /data/local/tmp/scion-pinch.sh
}
lift() { sh "for slot in 0 1; do sendevent $touch 3 47 \$slot; sendevent $touch 3 57 4294967295; done; sendevent $touch 1 330 0; sendevent $touch 0 0 0"; }

cd "$root" || exit 2
cargo run -q -p scion-cli --bin scion -- dev --once --platform android --dir crates/scion-cli/tests/fixtures/gestures || exit 2
navigation=$(sh settings get secure navigation_mode | tr -d '\r')
sh cmd overlay enable-exclusive --category com.android.internal.systemui.navbar.gestural >/dev/null
sh settings put global enable_back_animation 1
trap 'sh settings put system user_rotation 0; sh cmd overlay enable-exclusive --category com.android.internal.systemui.navbar.$([ "$navigation" = 2 ] && echo gestural || echo threebutton) >/dev/null' EXIT

page Zoom; at=$(where "A pattern"); shot zoom-0
if [ -n "$touch" ] && [ -n "$at" ]; then
  pinch $at 60 360; look zoom-1 "larger, with the same point between the fingers"
  lift; sleep 1; look zoom-2 "it stays as large"
  sh input swipe $at $((${at% *} - 300)) "${at#* }" 300; sleep 1; look zoom-3 "moved, and no edge inside its frame"
  pinch $at 360 60; lift; sleep 1; look zoom-4 "as in zoom-0"
else
  echo "not executed: two fingers, as this image does not allow \`adb root\`"
fi
if [ -n "$at" ]; then
  # One command each would leave too long between the taps.
  sh "input tap $at & sleep 0.12; input tap $at; wait"; sleep 1; look zoom-5 "two and a half times as large after a double tap"
  sees "Taps: 0"; check "a double tap is no tap" $?
  sh input tap $at; sees "Taps: 1"; check "one tap is told once" $?
fi
# A picture that is large when the phone is turned stays in sight, and nothing beside it.
if [ -n "$at" ]; then
  sh settings put system accelerometer_rotation 0; sh settings put system user_rotation 1; sleep 2; look zoom-6 "turned: the picture fills its place"
  sh settings put system user_rotation 0; sleep 2
fi

page Reorder; sees "First: Kyoto 1, Lisbon 2, Oaxaca 3"; check "forty rows in their order" $?
from=$(where "Kyoto 1"); to=$(where "Hanoi 5")
sh input draganddrop $from $to 1500; sleep 1
sees "First: Lisbon 2, Oaxaca 3"; r=$?; shot reorder; check "a row that was held goes where it is dragged" $r
# The first "Open" is that of the first row. A finger that rests on it lifts the row, and the button is not pressed.
from=$(where 'text="Open"'); to=$(where "Tromsø 4")
sh input draganddrop $from $to 1500; sleep 1
sees "First: Oaxaca 3, Tromsø 4, Lisbon 2"; r=$?; shot reorder-button; check "a row is lifted by its button too" $r
[ -z "$(where "Opened: L")" ]; check "and the button was not pressed" $?
sh input tap $(where 'text="Open"'); sees "Opened: Oaxaca 3"; check "a tap on it presses it" $?
from=$(where "Porto 6"); edge=$(bounds "Lisbon 8" | awk '{print int(($1+$3)/2), $4}')
sh input motionevent DOWN $from; sleep 1; sh input motionevent MOVE $edge; sleep 3; sh input motionevent MOVE $edge; sh input motionevent UP $edge; sleep 2
look reorder-edge "the list has scrolled, and every row is in its place with no gap"

page Grow; before=$(bounds "The card"); tap "The card"; sleep 0.5; look grow-1 "half way: the picture is cropped to its place and not squeezed, the switch is on, the mark 40 points beside its place"
sleep 3; after=$(bounds "The card"); [ -n "$after" ] && [ "$before" != "$after" ]; check "the card has grown" $?

page Counter; tap "One more"; sleep 0.1; look counter-1 "the old figure rolls out as the new one comes"
sees "129 nights"; check "the figure is the new one" $?

page Rows; look rows "no word is cut, and a button that does not fit has a line of its own"

page Cards; sees "Lisbon 2"; card=$(bounds "Lisbon 2"); tap "Lisbon 2"; sleep 0.15; look cards-1 "the page is growing out of its card"
sees "Drag from the left edge"; check "the page has opened" $?
middle=$((height / 2)); at=1
sh input motionevent DOWN 1 $middle
for part in 1 2 3 4 5 6 7 8; do at=$((width * part * 6 / 100)); sh input motionevent MOVE $at $((middle + part * 10)); done
look cards-2 "the page is a card under the finger, at $at, and the places are seen behind it"
sh input motionevent MOVE $((at / 8)) $middle; sh input motionevent MOVE 2 $middle; sh input motionevent CANCEL 2 $middle
sleep 1; sees "Drag from the left edge"; r=$?; look cards-3 "given up: the page is back in its place, and was seen all the way"; check "a gesture given up leaves the page" $r
sh input swipe 1 $middle $((width * 7 / 10)) $middle 400; sleep 0.1; look cards-4 "the page goes into its card"
sleep 1; [ "$(bounds "Lisbon 2")" = "$card" ]; r=$?; look cards-5 "the card is there, whole"; check "the page has gone back into its card" $r
sh pidof $app >/dev/null; check "and the app is still open" $?
echo "pictures: $out"
exit $failed
