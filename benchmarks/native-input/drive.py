#!/usr/bin/env python3
"""Drives the native input app from outside with real touches and checks what its native views did.

    drive.py android --serial emulator-5554 --apk target/android/native-input.apk --out report.json
    drive.py ios --udid <simulator> --agent-device "agent-device --udid <simulator>" --out report.json
    drive.py web --dist dist-native-input --out report.json

The exit code is 0 when nothing failed. A scenario that could not run is `not_run`, with the reason,
and is never counted as a pass. See docs/MOTION_ACCEPTANCE.md.
"""

import argparse
import json
import os
import subprocess
import sys
import time

import checks as c
from platforms import Android, IOS, Web

DRAG = 160.0
# What the app's Jump button asks of its scroller, in points (`JUMP` in examples/native-input).
JUMP = 400.0
SCENARIOS = []


def scenario(name, needs=None):
    """Registers a scenario; `needs` names a method of the platform it cannot do without."""
    def add(run):
        SCENARIOS.append((name, needs, run))
        return run
    return add


class Driver:
    """Sends input to one platform and waits for the app to be at rest after it."""

    def __init__(self, platform, patience=25.0, pictures=None):
        self.platform, self.patience, self.pictures = platform, patience, pictures
        self.last, self.unread, self.latest = None, [], []

    def reports(self):
        """The last few reports, oldest first."""
        self.unread += self.platform.lines()
        whole = c.whole(self.unread)
        self.latest = (self.latest + c.states(self.unread[:whole]))[-4:]
        del self.unread[:whole]
        return self.latest

    def settle(self, ready=lambda state: True, after=None):
        """The app's report once it is at rest and `ready`."""
        after = after if after is not None else (self.last["seq"] if self.last else 0)
        until = time.monotonic() + self.patience
        while time.monotonic() < until:
            state = c.settled(self.reports(), after)
            if state and ready(state):
                self.last, self.platform.scale = state, state["os_scale"]
                return state
            time.sleep(0.2)
        latest = self.reports()
        raise c.Silent(f"no report the scenario waits for in {self.patience:g} s after number {after}; the last is "
                       f"{latest[-1]['seq'] if latest else 'missing'}"
                       + (f", viewport {latest[-1]['viewport']}" if latest else ""))

    def act(self, action, ready=lambda state: True):
        """Runs `action` and returns the report after it."""
        action()
        reports = self.reports()
        return self.settle(ready, reports[-1]["seq"] if reports else 0)

    def middle(self, role):
        """Where a finger can touch `role`, in points."""
        view = self.last["views"].get(role)
        if not view or view["seen"] is None:
            raise c.Silent(f"{role} is not on screen")
        x, y, width, height = view["seen"]
        return x + width / 2, y + height / 2

    def tap(self, role, ready=lambda state: True):
        at = self.middle(role)
        return self.act(lambda: self.platform.tap(*at), ready)

    def drag(self, role, dx, dy):
        x, y = self.middle(role)
        return self.act(lambda: self.platform.drag(x, y, x + dx, y + dy))

    def same_screen(self, before, state):
        """Compares the screen with `before`. Two that differ are kept, to look at.

        Android shows a scrollbar for a moment when an app comes back, so a difference has to last.
        """
        for wait in (0, 1, 2):
            time.sleep(wait)
            after = self.platform.screenshot()
            outcome = c.screenshot_check(before, after, state, self.platform.status_bar)
            if outcome["ok"]:
                break
        if self.pictures and not outcome["ok"]:
            os.makedirs(self.pictures, exist_ok=True)
            for name, picture in (("before", before), ("after", after)):
                with open(os.path.join(self.pictures, f"{state['seq']}-{name}.png"), "wb") as out:
                    out.write(picture)
        return outcome

    def open(self, page):
        """`page` from its top: leaving a page forgets how far it was scrolled."""
        if self.last["page"] == page:
            self.tap("nav_layout" if page != "layout" else "nav_text")
        return self.tap(f"nav_{page}", lambda state: state["page"] == page)


@scenario("a long page scrolls")
def long_page(d):
    before = d.open("touch")
    view = before["views"]["scroller"]
    yield c.check("the page is longer than the screen", view["scroll"][3] > view["window"][3] * 2, view["scroll"][3])
    after = d.drag("label", 0, -DRAG)
    yield c.moved("drag up", before, after, DRAG, d.platform.slack)
    yield c.moved("drag down", after, d.drag("label", 0, DRAG / 2), -DRAG / 2, d.platform.slack)


@scenario("what scrolls out of a page is not drawn over what is above it")
def kept_inside(d):
    before = d.open("touch")
    picture = d.platform.screenshot()
    after = d.drag("label", 0, -DRAG)
    yield c.moved("drag up", before, after, DRAG, d.platform.slack)
    yield c.kept_inside(picture, d.platform.screenshot(), before, d.platform.status_bar, d.platform.origin[1])


def drag_from(role):
    def run(d):
        before = d.open("touch")
        after = d.drag(role, 0, -DRAG)
        yield c.moved(f"drag from the {role}", before, after, DRAG, d.platform.slack)
        yield c.taps(f"drag from the {role}", before, after)
    return run


for role in ("button", "card", "input"):
    scenario(f"a drag that starts on a {'text input' if role == 'input' else role} scrolls and taps nothing")(drag_from(role))


@scenario("a tap fires, before and after a drag")
def taps(d):
    before = d.open("touch")
    for role in ("button", "card"):
        after = d.tap(role)
        yield c.taps(f"tap the {role}", before, after, **{role: 1})
        yield c.still(f"tap the {role}", before, after)
        before = after
    dragged = d.drag("card", 0, -DRAG / 2)
    yield c.taps("drag from the card", before, dragged)
    yield c.taps("tap the card again", dragged, d.tap("card"), card=1)


@scenario("a scroll from code reaches the scroll handler", "scroll_from_code")
def scroll_from_code(d):
    """The platform scrolls from inside the flush that asks for it, and tells the handler before it returns:
    the host must take that call without losing it or crashing (Android aborted here once)."""
    before = d.open("touch")
    after = d.tap("jump", lambda state: state["taps"]["jump"] > before["taps"]["jump"])
    yield c.moved("jump", before, after, JUMP, d.platform.slack)
    yield c.taps("jump", before, after, jump=1)
    yield c.check("the scroll handler was told", after["scrolls"] > before["scrolls"], after["scrolls"] - before["scrolls"])


@scenario("a page scrolls around a host-first native view", "has_native_view")
def around_host_view(d):
    for role in ("card", "button"):
        before = d.open("host")
        after = d.drag(role, 0, -DRAG)
        yield c.moved(f"drag from the {role}", before, after, DRAG, d.platform.slack)
        yield c.taps(f"drag from the {role}", before, after)


@scenario("a host-first native view keeps the drags that start on it", "has_native_view")
def inside_host_view(d):
    before = d.open("host")
    after = d.drag("native", 0, -DRAG)
    yield c.moved("drag from the native view", before, after, DRAG, d.platform.slack, role="native")
    yield c.still("drag from the native view", before, after)


@scenario("a vertical scroller inside the page scrolls first")
def nested_down(d):
    before = d.open("nested")
    after = d.drag("inner_down", 0, -DRAG / 2)
    yield c.moved("drag up", before, after, DRAG / 2, d.platform.slack, role="inner_down")
    yield c.still("drag up", before, after)
    yield c.taps("drag up", before, after)
    back = d.drag("inner_down", 0, DRAG)
    yield c.taps("tap inside the scroller", back, d.tap("inner_card"), inner=1)


@scenario("a horizontal scroller takes horizontal drags and leaves the page vertical ones")
def nested_across(d):
    before = d.open("nested")
    after = d.drag("inner_across", -DRAG, 0)
    yield c.moved("drag left", before, after, DRAG, d.platform.slack, role="inner_across", axis=0)
    yield c.still("drag left", before, after)
    down = d.drag("inner_across", 0, -DRAG)
    yield c.moved("drag up", after, down, DRAG, d.platform.slack)
    yield c.still("drag up", after, down, role="inner_across")


@scenario("every text fits the box layout gave it")
def text_fits(d):
    yield from c.text_checks(d.open("text"))


@scenario("a hidden text is not visible until it is shown")
def hidden_text(d):
    yield c.hidden_check(d.open("text"), False)
    yield c.hidden_check(d.tap("toggle", lambda s: s["views"]["hidden"]["seen"]), True)
    yield c.hidden_check(d.tap("toggle", lambda s: not s["views"]["hidden"]["seen"]), False)


@scenario("the layout has the shape its width asks for")
def layout(d):
    yield from c.layout_checks(d.open("layout"))


def change_and_return(d, setting, value, during, page="text", ready=lambda state: True):
    """Runs `during` with `setting` at `value`, then checks that nothing is left of it."""
    first = d.open(page)
    before = d.platform.screenshot()
    try:
        changed = d.act(lambda: d.platform.set(setting, value), lambda s: ready(s) and s["viewport"] != first["viewport"])
        yield from during(first, changed)
    finally:
        # Also when a check above could not be made, so that the next scenario starts clean.
        d.platform.set(setting, None)
    d.act(lambda: None, lambda s: s["viewport"] == first["viewport"])
    after = d.open(page)
    yield c.came_back(first, after)
    yield d.same_screen(before, first)



@scenario("text follows the system text size, up to the largest", "font_scale")
def font_scale(d):
    scales = []
    def during(first, changed):
        scales.append(changed["viewport"]["font_scale"])
        yield from c.fonts_grew(first, changed)
        yield from c.text_checks(changed)
    for value in d.platform.font_scale:
        yield from change_and_return(d, "font_scale", value, during)
        # Where the setting is a number, the app must have been told that number.
        if isinstance(value, float):
            yield c.check(f"the app was told {value}", scales[-1] == value, scales[-1])
    yield c.check("the largest setting is the largest scale", scales == sorted(set(scales)), scales)


@scenario("sizes stay right when the display size changes", "density")
def density(d):
    def during(first, changed):
        yield c.check("the platform draws at another density", changed["os_scale"] != first["os_scale"], changed["os_scale"])
        yield from c.text_checks(changed)
        yield from c.layout_checks(d.open("layout"))
        # Touches and scrolling are in the new pixels too.
        before = d.open("touch")
        yield c.moved("drag up", before, d.drag("card", 0, -DRAG), DRAG, d.platform.slack)
    for value in d.platform.density:
        yield from change_and_return(d, "density", value, during)
    yield from change_and_return(d, "density", d.platform.density[0], lambda _, now: c.layout_checks(now), page="layout")


@scenario("the layout follows the window from narrow to wide", "size")
def resize(d):
    classes = set()
    def during(_, changed):
        classes.add(c.width_class(changed["viewport"]["width"]))
        yield from c.layout_checks(changed)
    for value in d.platform.size:
        yield from change_and_return(d, "size", value, during, page="layout")
    yield c.check("more than one width class was shown", len(classes) > 1, sorted(classes))


@scenario("the layout follows a fold", "fold")
def fold(d):
    for value in d.platform.fold:
        yield from change_and_return(d, "fold", value, lambda _, now: c.layout_checks(now), page="layout")


@scenario("the layout follows a rotation", "rotation")
def rotation(d):
    def during(first, changed):
        yield c.check("the window turned", changed["viewport"]["width"] > changed["viewport"]["height"], changed["viewport"])
        yield from c.layout_checks(changed)
    yield from change_and_return(d, "rotation", "landscape", during, page="layout")


@scenario("dark mode comes and goes without a trace", "dark")
def dark_mode(d):
    def during(first, changed):
        yield c.check("the app was told", changed["viewport"]["dark"] != first["viewport"]["dark"], changed["viewport"]["dark"])
        yield from c.text_checks(changed)
    yield from change_and_return(d, "dark", d.platform.dark, during)


@scenario("many changes in a row leave nothing behind", "churn")
def churn(d):
    first = d.open("text")
    before = d.platform.screenshot()
    try:
        for _ in range(3):
            for setting, value in d.platform.churn:
                d.platform.set(setting, value)
    finally:
        for setting, _ in d.platform.churn:
            d.platform.set(setting, None)
    after = d.act(lambda: None, lambda s: s["viewport"] == first["viewport"])
    yield c.came_back(first, after)
    yield from c.text_checks(after)
    yield d.same_screen(before, first)


@scenario("the app is where it was after a visit to the home screen", "leave")
def background(d):
    d.open("touch")
    d.tap("button")
    before = d.drag("card", 0, -DRAG)
    picture = d.platform.screenshot()
    after = d.act(d.platform.leave, lambda s: "Background" in s["lifecycle"][len(before["lifecycle"]):])
    events = after["lifecycle"][len(before["lifecycle"]):]
    yield c.check("the app went to the background and came back", events[-1:] == ["Foreground"], events)
    yield c.came_back(before, after)
    yield d.same_screen(picture, before)


def run(driver, only=None):
    """Every scenario's result, in order."""
    results = []
    for name, needs, steps in SCENARIOS:
        if only and only not in name:
            continue
        platform, found = driver.platform, []
        kind = platform.synthetic_for(name, needs)
        if needs and not getattr(platform, needs, None):
            outcome = c.result(name, kind, reason=platform.lacks.get(needs, f"{platform.name} has no {needs}"))
        else:
            try:
                # Where things are now, whatever the scenario before left behind.
                driver.act(lambda: None)
                for found_check in steps(driver):
                    found.append(found_check)
                outcome = c.result(name, kind, found)
            except (c.Silent, KeyError, OSError, ValueError, RuntimeError, subprocess.TimeoutExpired) as error:
                # The app or its view went away: that is a failure, not a scenario that could not run.
                found.append(c.check("the scenario reached its end", False, f"{type(error).__name__}: {error}"))
                outcome = c.result(name, kind, found)
        print(f"{outcome['status']:8} {outcome['input']:10} {name}" + (f": {outcome['reason']}" if outcome["reason"] else ""), flush=True)
        for failed in outcome["checks"]:
            if not failed["ok"]:
                print(f"           {failed['what']} (got {failed['got']})", flush=True)
        results.append(outcome)
    return results


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--out", help="write the report here")
    parser.add_argument("--only", help="run the scenarios whose name contains this")
    kinds = parser.add_subparsers(dest="kind", required=True)
    for kind in (Android, IOS, Web):
        kind.arguments(kinds.add_parser(kind.name, help=kind.__doc__.splitlines()[0]))
    args = parser.parse_args(argv)
    platform = {k.name: k for k in (Android, IOS, Web)}[args.kind](args)
    try:
        platform.launch()
        driver = Driver(platform, pictures=args.out and os.path.splitext(args.out)[0] + "-differ")
        first = driver.settle()
        results = run(driver, args.only)
    except (c.Silent, RuntimeError, OSError, subprocess.TimeoutExpired) as error:
        print(f"not a pass: the app never reported: {error}", file=sys.stderr)
        return 1
    finally:
        platform.restore()
    counts = c.summary(results)
    report = {"platform": first["platform"], "device": first["device"], "input": platform.input, "summary": counts, "scenarios": results}
    for kind, by_status in counts.items():
        print(f"{kind}: " + ", ".join(f"{count} {status}" for status, count in by_status.items()))
    if args.out:
        os.makedirs(os.path.dirname(os.path.abspath(args.out)), exist_ok=True)
        with open(args.out, "w", encoding="utf-8") as out:
            json.dump(report, out, indent=1, ensure_ascii=False)
            out.write("\n")
    why = c.reasons(results)
    for reason in why:
        print(f"not a pass: {reason}", file=sys.stderr)
    return 1 if why else 0


if __name__ == "__main__":
    sys.exit(main())
