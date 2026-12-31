#!/bin/bash
# What two fingers, a long press and a swipe back do on an Android emulator, in one go. The pages are those of
# `crates/scion-cli/tests/fixtures/gestures`.
#
#   scripts/android-gestures.sh <serial>       # an emulator that is up, with API 34 or later
#
# It prints `passed` or `failed` for what can be read off the screen, `look` with the name of a picture for what has to be
# seen, and `not executed` for what this image does not allow. It ends with 1 if something failed. The pictures are in the
# folder that it names at the end. A pinch, a double tap and a swipe back that waits need `adb root`: they are written to the
# touch screen itself, because `adb shell input` has one finger and starts a program for each of its events.
set -u
serial=${1:?usage: $0 <serial of an emulator>}
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
app=dev.scion.gestures
fixture=crates/scion-cli/tests/fixtures/gestures
out=$(mktemp -d "${TMPDIR:-/tmp}/scion-gestures.XXXXXX"); failed=0
on() { adb -s "$serial" "$@"; }
# One string, as the shell of the device reads it.
sh() { on shell "$1" </dev/null | tr -d '\r'; }
# Newer images have only the second.
[[ "$(sh 'getprop ro.kernel.qemu; getprop ro.boot.qemu')" = *1* ]] || { echo "$serial is no emulator, and this changes its settings"; exit 2; }
api=$(sh 'getprop ro.build.version.sdk')
[ "${api:-0}" -ge 34 ] || { echo "API ${api:-unknown} has no back gesture that an app can follow: 34 or later"; exit 2; }

shot() { on exec-out screencap -p >"$out/$1.png"; }
check() { if [ "$2" = 0 ]; then echo "passed  $1"; else echo "failed  $1"; shot "failed-$(echo "$1" | tr -c 'a-zA-Z0-9\n' '-')"; failed=1; fi; }
look() { shot "$1"; echo "look    $1.png: $2"; }
not_executed() { echo "not executed: $1"; }

# read <what> [text]: something about the screen, from what the system tells a screen reader of it.
#   middle <text>   the middle of what says exactly that, or has it as its description
#   bounds <text>   its left, top, right and bottom
#   beside <text>   the middle of the "Open" on the same line
#   even            nothing, if the rows of the list lie one pitch from each other; otherwise where they are
#   says <text>     yes, if something on the screen has that in it
read_screen() {
  sh 'uiautomator dump /sdcard/scion.xml >/dev/null 2>&1; cat /sdcard/scion.xml' | python3 -I -c '
import html, re, sys
what, text = sys.argv[1], (sys.argv + [""])[2]
found = []
for tag in re.findall(r"<node [^>]*>", sys.stdin.read()):
    of = lambda name: html.unescape((re.search(name + "=\"([^\"]*)\"", tag) or [0, ""])[1])
    box = re.search(r"bounds=\"\[(-?\d+),(-?\d+)\]\[(-?\d+),(-?\d+)\]\"", tag)
    if box:
        found.append((of("text"), of("content-desc"), tuple(map(int, box.groups()))))
middle = lambda box: ((box[0] + box[2]) // 2, (box[1] + box[3]) // 2)
named = lambda name: next((box for shown, said, box in found if name in (shown, said)), None)
if what == "says":
    print("yes" if any(text in shown or text in said for shown, said, _ in found) else "")
elif what == "even":
    row = re.compile(r"(Kyoto|Lisbon|Oaxaca|Troms\S|Hanoi|Porto) \d+$")
    # The first and the last may be cut off by the edge of the list.
    tops = sorted(middle(box)[1] for shown, _, box in found if row.match(shown))[1:-1]
    steps = [b - a for a, b in zip(tops, tops[1:])]
    print("" if len(steps) > 4 and max(steps) - min(steps) <= 2 else f"rows at {tops}")
elif what == "beside":
    line = named(text)
    if line:
        at = middle(line)[1]
        print(*next((middle(box) for shown, _, box in found if shown == "Open" and box[1] <= at <= box[3]), ()))
else:
    box = named(text)
    if box:
        print(*(middle(box) if what == "middle" else box))
' "$@"
}
where() { read_screen middle "$1"; }
bounds() { read_screen bounds "$1"; }
sees() { for _ in 1 2 3 4 5 6; do [ -n "$(read_screen says "$1")" ] && return 0; sleep 1; done; return 1; }
tap() {
  for _ in 1 2 3 4 5 6; do at=$(where "$1"); [ -n "$at" ] && { sh "input tap $at"; return 0; }; sleep 1; done
  echo "        nothing on the screen says: $1"; return 1
}
page() { sh "am start -S -W -n $app/dev.scion.runner.ScionActivity" >/dev/null; sees Zoom && tap "$1"; sleep 2; }
# hold <x> <y> <x> <y> [seconds]: a finger that rests, goes to another place, stays there and lifts. Without root: an app does
# not mind that each event comes from a program of its own.
hold() {
  local x=$1 y=$2 to_x=$3 to_y=$4
  sh "input motionevent DOWN $x $y; sleep 1; for part in 1 2 3 4 5 6; do input motionevent MOVE \$(($x + ($to_x - $x) * part / 6)) \$(($y + ($to_y - $y) * part / 6)); done; sleep ${5:-0}; input motionevent UP $to_x $to_y"
}

# The touch screen itself. An event with no pressure is a finger that only hovers.
size=$(sh 'wm size' | tail -1 | sed 's/.*: //'); width=${size%x*}; height=${size#*x}; middle=$((height / 2))
on root >/dev/null 2>&1; on wait-for-device
touch= max_x= max_y=
screens() { # <what `getevent -pl` says>: the devices with fingers, and how far they reach; the emulator's first display first
  python3 -I -c '
import re, sys
known = []
for part in re.split(r"(?m)^add device ", sys.stdin.read())[1:]:
    device = re.search(r"(/dev/input/\S+)", part)[1]
    reach = [re.search(axis + r"\s*:.*?max (\d+)", part) for axis in ("ABS_MT_POSITION_X", "ABS_MT_POSITION_Y")]
    if all(reach):
        known.append((not re.search(r"name:\s*\"[^\"]*_1\"", part), device, reach[0][1], reach[1][1]))
for _, device, x, y in sorted(known, key=lambda it: it[0]):
    print(device, x, y)
'
}
# events <step>...: writes them to a script on the device and runs it. down/move/up <slot> <x> <y>, wait <seconds>.
events() {
  python3 -I - "$touch" "$width" "$height" "$max_x" "$max_y" "$@" >"$out/events.sh" <<'P'
import sys
device, (width, height, most_x, most_y), steps = sys.argv[1], map(int, sys.argv[2:6]), sys.argv[6:]
down = set()
def send(*events):
    print("; ".join(f"sendevent {device} {kind} {code} {value}" for kind, code, value in events))
def place(x, y):
    return (3, 53, round(float(x) * most_x / width)), (3, 54, round(float(y) * most_y / height))
for step in steps:
    what, *of = step.split()
    if what == "wait":
        print(f"sleep {of[0]}")
    elif what == "sync":
        send((0, 0, 0))
    elif what == "down":
        slot = int(of[0])
        send((3, 47, slot), (3, 57, 100 + slot), *place(*of[1:]), (3, 48, 5), (3, 58, 512), *([] if down else [(1, 330, 1)]))
        down.add(slot)
    elif what == "move":
        send((3, 47, int(of[0])), *place(*of[1:]))
    elif what == "up":
        slot = int(of[0]); down.discard(slot)
        send((3, 47, slot), (3, 58, 0), (3, 57, 4294967295), *([] if down else [(1, 330, 0)]))
P
  on push "$out/events.sh" /data/local/tmp/scion-events.sh >/dev/null; sh 'sh /data/local/tmp/scion-events.sh'
}
# line <slot> <x> <y> <x> <y>: ten moves, one a line.
line() { python3 -I -c 'import sys; s, *p = sys.argv[1:]; a, b, c, d = map(int, p); [print("move", s, a + (c - a) * i // 10, b + (d - b) * i // 10) or print("sync") for i in range(1, 11)]' "$@"; }
play() { local steps=(); while IFS= read -r step; do steps+=("$step"); done; events "${steps[@]}"; }
# pinch <x> <y> <from> <to>: two fingers side by side around a point, each so far from it. They stay down until `lift`.
pinch() {
  { echo "down 0 $(($1 - $3)) $2"; echo "down 1 $(($1 + $3)) $2"; echo sync
    for part in 1 2 3 4 5 6 7 8 9 10; do apart=$(($3 + ($4 - $3) * part / 10)); echo "move 0 $(($1 - apart)) $2"; echo "move 1 $(($1 + apart)) $2"; echo sync; done; } | play
}
lift() { printf '%s\n' "up 0" "up 1" sync | play; }

[ "${SCION_GESTURES_ONLY_READ:-}" = 1 ] && return 0 2>/dev/null  # For whoever sources this to try its parts.

cd "$root" || exit 2
export ANDROID_SERIAL=$serial
cargo run -q -p scion-cli --bin scion -- dev --once --platform android --dir "$fixture" || exit 2
# `scion dev` ends well with no device, too.
[ -n "$(sh "pm path $app")" ] || { echo "$app was not installed on $serial"; exit 2; }
on logcat -b crash -c
navigation=$(sh 'settings get secure navigation_mode')
trap 'sh "settings put system user_rotation 0; cmd overlay enable-exclusive --category com.android.internal.systemui.navbar.$([ "$navigation" = 2 ] && echo gestural || echo threebutton)" >/dev/null' EXIT
sh 'cmd overlay enable-exclusive --category com.android.internal.systemui.navbar.gestural; settings put global enable_back_animation 1; settings put system accelerometer_rotation 0; settings put system user_rotation 0' >/dev/null

# Which of the touch screens is the one that is seen: the one on which a tap opens a page.
if [ "$(sh 'id -u')" = 0 ]; then
  sh "am start -S -W -n $app/dev.scion.runner.ScionActivity" >/dev/null; sees Zoom; at=$(where Rows)
  while read -r device x y; do
    [ -n "$device" ] || continue
    touch=$device max_x=$x max_y=$y; printf '%s\n' "down 0 $at" sync "wait 0.05" "up 0" sync | play
    sleep 1; sees Milk && break; touch=
  done <<<"$(sh 'getevent -pl' | screens)"
fi
[ -n "$touch" ] && echo "touch screen: $touch" || not_executed "two fingers, a double tap and a swipe back that waits: this image does not allow \`adb root\`, or no touch screen answered"

page Zoom; at=$(where "A pattern"); [ -n "$at" ]; check "the picture is there" $?; shot zoom-0
sh "input tap $at"; sees "Taps: 1"; check "one tap is told once" $?
if [ -n "$touch" ]; then
  pinch $at 60 360; look zoom-1 "larger, with the same point between the fingers"
  lift; sleep 1; look zoom-2 "it stays as large"
  sh "input swipe $at $((${at% *} - 300)) ${at#* } 300"; sleep 1; look zoom-3 "moved, and nothing beside the picture"
  pinch $at 360 60; lift; sleep 1; look zoom-4 "as in zoom-0"
  printf '%s\n' "down 0 $at" sync "wait 0.03" "up 0" sync "wait 0.08" "down 0 $at" sync "wait 0.03" "up 0" sync | play; sleep 1
  look zoom-5 "two and a half times as large after a double tap"
  sees "Taps: 1"; check "a double tap is no tap" $?
  sh 'settings put system user_rotation 1'; sleep 3; look zoom-6 "the phone is turned: the picture fills its place"
  sh 'settings put system user_rotation 0'; sleep 3
fi

page Reorder; sees "First: Kyoto 1, Lisbon 2, Oaxaca 3"; check "forty rows in their order" $?
at=$(where "Porto 6"); sh "input swipe $at ${at% *} $((${at#* } - 500)) 300"; sleep 1
sees "First: Kyoto 1, Lisbon 2, Oaxaca 3"; r=$?; [ -z "$(where "Kyoto 1")" ]; check "a finger that does not wait scrolls the list" $((r + $?))
page Reorder; hold $(where "Kyoto 1") $(where "Hanoi 5"); sleep 1
sees "First: Lisbon 2, Oaxaca 3, Tromsø 4"; check "a row that was held goes where it is dragged" $?
hold $(read_screen beside "Lisbon 2") $(read_screen beside "Tromsø 4"); sleep 1
sees "First: Oaxaca 3, Tromsø 4, Lisbon 2"; check "a row is lifted by its button too" $?
[ -z "$(read_screen says "Opened: L")" ]; check "and the button was not pressed" $?
sh "input tap $(read_screen beside "Oaxaca 3")"; sees "Opened: Oaxaca 3"; check "a tap on it presses it" $?
page Reorder; hold $(where "Lisbon 2") $(where "Oaxaca 9") 3; sleep 2
[ -z "$(where "Kyoto 1")" ]; check "held at the edge, the list scrolls" $?
uneven=$(read_screen even); [ -z "$uneven" ] || echo "        $uneven"; [ -z "$uneven" ]; check "and every row is in its place, with no gap" $?
shot reorder-edge

page Grow; before=$(bounds "The card"); tap "The card"; sleep 0.4
look grow-1 "half way: the picture is cropped to its place and not squeezed, the switch is on, the mark 40 points beside its place"
sleep 3; after=$(bounds "The card"); [ -n "$after" ] && [ "$before" != "$after" ]; check "the card has grown" $?; shot grow-2

page Counter; tap "One more"; look counter-1 "the old figure rolls out as the new one comes, or is gone"
sees "129 nights"; check "the figure is the new one" $?

page Rows; look rows "no word is cut, and a button that does not fit has a line of its own"

page Cards; card=$(bounds "Lisbon 2"); tap "Lisbon 2"; look cards-1 "the page is growing out of its card, or is open"
sees "Drag from the left edge"; check "the page has opened" $?
if [ -n "$touch" ]; then
  { echo "down 0 2 $middle"; echo sync; line 0 2 $middle $((width / 2)) $((middle + 80)); } | play
  look cards-2 "the page is a card under the finger, at $((width / 2)), and the places are seen behind it"
  { line 0 $((width / 2)) $((middle + 80)) 4 $middle; echo "wait 0.3"; echo "up 0"; echo sync; } | play
  look cards-3 "given up: the page is whole on its way back, and the places are behind it until it is there"
  sleep 1; sees "Drag from the left edge"; check "a gesture given up leaves the page" $?
fi
sh "input swipe 2 $middle $((width * 7 / 10)) $middle 400"; look cards-4 "the page goes into its card, or is in it"
sleep 1; [ -n "$card" ] && [ "$(bounds "Lisbon 2")" = "$card" ]; check "the page has gone back into its card" $?; shot cards-5
[ -n "$(sh "pidof $app")" ]; check "and the app is still open" $?
[ -z "$(sh 'logcat -d -b crash' | grep "$app")" ]; check "nothing crashed" $?
echo "pictures: $out"
exit $failed
