"""The driver against an app made of numbers: what it must pass, and each old defect it must catch."""

import contextlib
import io
import json
import os
import struct
import subprocess
import unittest
import zlib
from unittest import mock

import checks as c
import drive
import platforms

HERE = os.path.dirname(os.path.abspath(__file__))


def png(rows, filters=None, bpp=3):
    """A PNG of `rows` of bytes, each stored with its filter."""
    raw, last = b"", bytes(len(rows[0]))
    for filter_, row in zip(filters or [0] * len(rows), rows):
        def before(i):
            a, b, z = (row[i - bpp] if i >= bpp else 0), last[i], (last[i - bpp] if i >= bpp else 0)
            paeth = min((a, b, z), key=lambda v: abs(a + b - z - v))
            return (0, a, b, (a + b) // 2, paeth)[filter_]
        raw += bytes([filter_, *((v - before(i)) & 255 for i, v in enumerate(row))])
        last = row
    chunk = lambda kind, body: struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))
    header = struct.pack(">IIBBBBB", len(rows[0]) // bpp, len(rows), 8, {3: 2, 4: 6}[bpp], 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")


class FakeApp(platforms.Platform):
    """The native input app on a 400 x 900 phone at 2 pixels per point. `fault` puts an old defect back."""

    name = "fake"
    has_native_view = rotation = True
    font_scale, density, size, dark = (1.3, 2.0), (1.5, 2.5), ("320x640", "700x1000"), "yes"
    churn = (("font_scale", 2.0), ("density", 1.5), ("density", None), ("font_scale", None))
    lacks = {"fold": "it does not fold"}
    PAGES = ("touch", "host", "nested", "text", "layout")

    def __init__(self, fault=None):
        self.fault, self.seq, self.page, self.taps = fault, 0, "touch", {"button": 0, "card": 0, "inner": 0, "jump": 0}
        self.scrolls = 0
        self.settings = {}
        self.offsets, self.revealed, self.lifecycle, self.restored = {}, False, [], False

    def viewport(self):
        width, height = map(float, (self.settings.get("size") or "400x900").split("x"))
        if self.settings.get("rotation"):
            width, height = height, width
        ratio = self.settings.get("density", 2.0) / 2.0
        return {"width": width / ratio, "height": height / ratio, "scale": 2.0 * ratio, "font_scale": self.settings.get("font_scale", 1.0),
                "dark": bool(self.settings.get("dark")), "safe": [0, 20, 0, 0], "keyboard": 0}

    def state(self):
        v = self.viewport()
        views, width, scale = {}, v["width"], v["font_scale"]
        # The old density defect: what is on screen keeps its pixels.
        stuck = 2.0 / v["scale"] if self.fault == "density" else 1.0
        inner = width - 24
        plain = lambda x, y, w, h, **more: {"window": [x, y, w, h], "seen": [x, y, w, h], "scroll": None, "text": None, **more}

        def text(size, width, height=None, padding=0.0):
            font = size * (1.0 if self.fault == "font-scale" else scale) * stuck
            needed = size * scale * 1.2 + 2 * padding
            clipped = 6.0 if self.fault == "clipped" and size == 28 else 0.0
            return {"text": [font, width * 0.8, needed + clipped]}, height or needed

        for i, page in enumerate(self.PAGES):
            views[f"nav_{page}"] = plain(i * width / 5, 20, width / 5, 44)
        content = 400.0 if self.fault == "short" else 3000.0
        views["scroller"] = plain(0, 64, width, v["height"] - 64, scroll=[*self.offsets.get("scroller", (0.0, 0.0)), width, content])
        y = 296.0
        for role in {"touch": ("button", "card", "input", "label", "jump"), "host": ("card", "button")}.get(self.page, ()):
            views[role] = plain(12, y, inner, 64)
            y += 76
        if self.page == "host":
            views["native"] = plain(12, y, inner, 200, scroll=[*self.offsets.get("native", (0.0, 0.0)), inner, 2000.0])
        if self.page == "nested":
            views["inner_card"] = plain(12, 296, inner, 64)
            views["inner_down"] = plain(12, 296, inner, 200, scroll=[*self.offsets.get("inner_down", (0.0, 0.0)), inner, 700.0])
            views["inner_across"] = plain(12, 508, inner, 96, scroll=[*self.offsets.get("inner_across", (0.0, 0.0)), 2000.0, 96.0])
        if self.page == "text":
            y = 80.0
            shown = self.revealed or self.fault == "hidden"
            for role, size in c.FONTS.items():
                if role == "label":
                    continue
                padding = 16.0 if role == "padded" else 0.0
                more, height = text(size, inner, 60.0 * scale if role == "toggle" else None, padding)
                views[role] = plain(12, y, inner, height, **more)
                y += height
            if not shown:
                views["hidden"]["seen"] = None
        if self.page == "layout":
            columns = 2 if self.fault == "columns" else max(1, min(6, int((inner + 8) // 158)))
            views["box"] = plain(12, 80, 72 * stuck, 72 * stuck)
            views["grid"] = plain(12, 160, inner, 200)
            for i in range(6):
                views[f"cell_{i}"] = plain(12 + i % columns * 160, 160 + i // columns * 64, 150, 56)
            beside = width >= 600
            views["half_a"], views["half_b"] = plain(12, 500, 100, 56), plain(200 if beside else 12, 500 if beside else 564, 100, 56)
        return {"kind": "state", "seq": self.seq, "platform": "Fake", "device": "none", "page": self.page,
                "width_class": c.width_class(width), "viewport": v, "os_scale": v["scale"], "taps": dict(self.taps),
                "scrolls": self.scrolls, "lifecycle": list(self.lifecycle), "views": views}

    def lines(self):
        self.seq += 1
        return [f"SCION-ACCEPT {json.dumps(self.state())}\n"]

    def under(self, x, y):
        """The roles under a finger, the innermost first."""
        def holds(view):
            left, top, width, height = view["seen"] or (0, 0, 0, 0)
            return left <= x < left + width and top <= y < top + height
        return [role for role, view in reversed(self.state()["views"].items()) if holds(view)]

    def tap(self, x, y):
        at = self.under(x, y)
        role = at[0]
        if role.startswith("nav_"):
            if role[4:] != self.page:
                self.offsets = {}
            self.page = role[4:]
        elif role in ("button", "card"):
            self.taps[role] += 1
        elif role == "jump":
            # Scrolled from code: the platform tells the handler from inside the flush, unless it lost that call.
            self.taps["jump"] += 1
            self.offsets["scroller"] = (0.0, 400.0)
            self.scrolls += self.fault != "jump-lost"
        elif "inner_card" in at:
            self.taps["inner"] += 1
        elif role == "toggle":
            self.revealed = not self.revealed

    def drag(self, x0, y0, x1, y1):
        start = self.under(x0, y0)
        takes = next(r for r in start if r in ("scroller", "native", "inner_down", "inner_across"))
        axis = 0 if abs(x1 - x0) > abs(y1 - y0) else 1
        if takes == "inner_across" and axis == 1:
            takes = "scroller"
        if self.fault == "touch-ios" and ((self.page == "host" and takes == "scroller") or start[0] in ("button", "input")):
            return
        if self.fault == "touch-android" and takes == "native" or self.fault == "nested" and takes == "inner_down":
            takes = "scroller"
        if self.fault == "tap-after-drag" and start[0] in self.taps:
            self.taps[start[0]] += 1
        offset = list(self.offsets.get(takes, (0.0, 0.0)))
        offset[axis] = max(0.0, offset[axis] - ((x1 - x0, y1 - y0)[axis]) * 0.95)
        self.offsets[takes] = offset
        # The page's scroll handler hears of every scroll, as on Android.
        self.scrolls += takes == "scroller"

    def set(self, setting, value):
        if value is None:
            self.settings.pop(setting, None)
        else:
            self.settings[setting] = value

    def leave(self):
        self.lifecycle += ["Background", "Foreground"]
        if self.fault == "forgets":
            self.offsets = {}

    def screenshot(self):
        state = self.state()
        view = json.dumps([state["views"], state["viewport"]]).encode()
        spilled = self.fault == "spills" and self.offsets.get("scroller", (0.0, 0.0))[1] > 0
        # The clock, the tabs, and one row for all the rest.
        rows = [bytes([self.seq & 255] * 6)] * 40 + [bytes([spilled] * 6)] * 88 + [struct.pack(">HI", 1, zlib.crc32(view))]
        return png(rows)

    def restore(self):
        self.restored = True


def results(fault=None, only=None, app=FakeApp):
    """What the real scenarios say about the fake app, by name."""
    with mock.patch.object(drive.time, "sleep", lambda _: None), contextlib.redirect_stdout(io.StringIO()):
        driver = drive.Driver(app(fault), patience=0.05)
        driver.settle()
        return {r["name"]: r for r in drive.run(driver, only)}


def failed(fault):
    return {name for name, r in results(fault).items() if r["status"] == "fail"}


class Scenarios(unittest.TestCase):
    def test_a_right_app_passes_everything_it_can_run(self):
        found = results()
        self.assertEqual({n: r["checks"] for n, r in found.items() if r["status"] == "fail"}, {})
        self.assertEqual([n for n, r in found.items() if r["status"] == "not_run"], ["the layout follows a fold"])
        self.assertEqual(c.reasons(list(found.values())), [])

    def test_the_old_touch_defect_is_caught_on_ios(self):
        self.assertEqual(failed("touch-ios"), {
            "a drag that starts on a button scrolls and taps nothing",
            "a drag that starts on a text input scrolls and taps nothing",
            "a page scrolls around a host-first native view",
        })

    def test_the_old_touch_defect_is_caught_on_android(self):
        self.assertEqual(failed("touch-android"), {"a host-first native view keeps the drags that start on it"})

    def test_the_old_text_size_defect_is_caught(self):
        self.assertIn("text follows the system text size, up to the largest", failed("font-scale"))

    def test_the_old_display_size_defect_is_caught(self):
        self.assertIn("sizes stay right when the display size changes", failed("density"))

    def test_other_defects_are_caught(self):
        for fault, name in {
            "short": "a long page scrolls",
            "nested": "a vertical scroller inside the page scrolls first",
            "tap-after-drag": "a tap fires, before and after a drag",
            "clipped": "every text fits the box layout gave it",
            "hidden": "a hidden text is not visible until it is shown",
            "columns": "the layout follows the window from narrow to wide",
            "spills": "what scrolls out of a page is not drawn over what is above it",
            "forgets": "the app is where it was after a visit to the home screen",
            "jump-lost": "a scroll from code reaches the scroll handler",
        }.items():
            with self.subTest(fault):
                self.assertIn(name, failed(fault))

    def test_a_scrollbar_that_fades_is_not_a_difference(self):
        class Flashes(FakeApp):
            flashes = 0

            def leave(self):
                super().leave()
                self.flashes = shown

            def screenshot(self):
                self.flashes -= 1
                return super().screenshot() if self.flashes < 0 else png([bytes(6)] * 128 + [b"\1" * 6])
        name = "the app is where it was after a visit to the home screen"
        for shown, status in ((1, "pass"), (3, "fail")):
            with self.subTest(shown):
                self.assertEqual(results(only=name, app=Flashes)[name]["status"], status)

    def test_an_app_that_stops_reporting_fails(self):
        class Dies(FakeApp):
            def drag(self, *_):
                self.lines = lambda: []
        found = results(only="long page", app=Dies)["a long page scrolls"]
        self.assertEqual(found["status"], "fail")
        self.assertIn("Silent", found["checks"][-1]["got"])

    def test_a_setting_is_put_back_when_the_scenario_breaks_off(self):
        class Breaks(FakeApp):
            def state(self):
                state = super().state()
                if "font_scale" in self.settings:
                    del state["views"]["size_12"]["window"]
                return state
        with mock.patch.object(drive.time, "sleep", lambda _: None), contextlib.redirect_stdout(io.StringIO()):
            app = Breaks()
            driver = drive.Driver(app, patience=0.05)
            driver.settle()
            found = drive.run(driver, "text size")
        self.assertEqual((found[0]["status"], app.settings), ("fail", {}))


class Results(unittest.TestCase):
    def test_no_check_is_no_pass(self):
        self.assertEqual(c.result("a", "native", [])["status"], "fail")
        self.assertEqual(c.result("a", "native", reason="no such setting")["status"], "not_run")
        self.assertEqual(c.result("a", "native", [c.check("x", True)], "broke off")["status"], "fail")
        with self.assertRaises(ValueError):
            c.result("a", "injected", [])

    def test_synthetic_input_is_not_proof_of_native_routing(self):
        only = [c.result("a", "synthetic", [c.check("x", True)])]
        self.assertEqual(c.summary(only)["native"]["pass"], 0)
        self.assertEqual(c.reasons(only), ["no scenario passed with native input"])

    def test_text_that_layout_gave_too_little_room_is_clipped(self):
        view = {"window": [0, 0, 100, 20], "seen": None, "scroll": None, "text": [17.0, 90.0, 23.0]}
        state = {"page": "x", "viewport": {"font_scale": 1.0}, "os_scale": 2.0, "views": {"size_17": view}}
        self.assertEqual([x["ok"] for x in c.text_checks(state)], [True, False, True])

    def test_a_height_is_rounded_up_to_a_point_and_no_further(self):
        for height, fits in ((21.5, True), (22.0, False)):
            view = {"window": [0, 0, 100, height], "seen": None, "scroll": None, "text": [17.0, 90.0, 20.0]}
            state = {"page": "x", "viewport": {"font_scale": 1.0}, "os_scale": 2.0, "views": {"size_17": view}}
            self.assertEqual(c.text_checks(state)[-1]["ok"], fits, height)


class Lines(unittest.TestCase):
    def test_a_line_whose_end_is_missing_waits(self):
        lines = ['SCION-ACCEPT {"seq": 1}', 'SCION-ACCEPT+ {"kind":', "other", 'SCION-ACCEPT  "state"}']
        self.assertEqual([c.whole(lines[:n]) for n in range(5)], [0, 1, 1, 3, 4])

    def test_rest_needs_new_reports_that_agree(self):
        said = lambda seq, page="text": {"seq": seq, "page": page}
        self.assertIsNone(c.settled([said(4), said(5)], after=3))
        self.assertIsNone(c.settled([said(5, "touch"), said(6)], after=3))
        self.assertEqual(c.settled([said(5), said(6)], after=3)["seq"], 6)

    def test_wm_output(self):
        self.assertEqual(platforms.wm("Physical density: 420\nOverride density: 500"), ("420", "500"))
        self.assertEqual(platforms.wm("Physical size: 1080x2400"), ("1080x2400", None))


class Pictures(unittest.TestCase):
    def test_every_png_filter_decodes(self):
        rows = [bytes((7 * y * x + 31 * x + y) & 255 for x in range(24)) for y in range(5)]
        for bpp in (3, 4):
            width, height, got, decoded = c.decode_png(png(rows, [0, 1, 2, 3, 4], bpp))
            self.assertEqual((width, height, got, [bytes(r) for r in decoded]), (24 // bpp, 5, bpp, rows))

    def test_the_rows_above_the_scroller_follow_the_origin_of_the_screenshot(self):
        # The scroller begins at 183 points on the page; the screenshot begins at 91.5, under the shell's toolbar.
        state = {"os_scale": 2.0, "viewport": {"safe": [0, 0, 0, 0]}, "views": {"scroller": {"window": [412.5, 183.0, 375.0, 687.0]}}}
        same, scrolled = [bytes(6)] * 400, [bytes(6)] * 200 + [b"\x01" * 6] * 200
        with_origin = c.kept_inside(png(same), png(scrolled), state, status_bar=False, origin_y=91.5)
        self.assertEqual((with_origin["ok"], with_origin["what"]), (True, "rows 0 to 183, above the scroller, stay as they are"))
        self.assertFalse(c.kept_inside(png(same), png(scrolled), state, status_bar=False)["ok"])

    def test_pixels_are_counted_below_the_mask(self):
        a, b = [bytes(12)] * 4, [b"\x01" * 12, bytes(12), bytes(11) + b"\x01", bytes(12)]
        self.assertEqual([c.pixels_differ(png(a), png(b), mask) for mask in (0, 1, 3)], [5, 1, 0])
        self.assertEqual(c.pixels_differ(png(a), png(a[:3])), -1)


class Frames(unittest.TestCase):
    def test_a_masked_frame_reads_back(self):
        for size in (5, 300, 70000):
            sent = platforms.frame(b"x" * size)
            head = {5: 2, 300: 4, 70000: 10}[size]
            mask, body = sent[head:head + 4], sent[head + 4:]
            clear = bytes(v ^ mask[i & 3] for i, v in enumerate(body))
            answer = bytes([sent[0], sent[1] & 127]) + sent[2:head] + clear
            self.assertEqual(platforms.read_frame(io.BytesIO(answer)), (True, 1, b"x" * size))


class Commands(unittest.TestCase):
    """What reaches the device, without one."""

    def test_android_puts_every_setting_back(self):
        sent = []
        answers = {"settings get system font_scale": "null", "settings get system accelerometer_rotation": "1",
                   "settings get system user_rotation": "0", "cmd uimode night": "Night mode: no",
                   "wm density": "Physical density: 420", "wm size": "Physical size: 1080x2400\nOverride size: 900x2000"}
        def run(*command, binary=False):
            sent.append(" ".join(command[4:]))
            return answers.get(sent[-1], "")
        args = mock.Mock(serial="emulator-5554", apk=None, fold_states="")
        log = mock.Mock(stdout=io.StringIO(""))
        with (mock.patch.object(platforms, "run", run), mock.patch.object(platforms.subprocess, "Popen", return_value=log),
              mock.patch.object(platforms.time, "sleep")):
            android = platforms.Android(args)
            android.launch()
            for setting, value in (*android.churn, ("size", android.size[1])):
                android.set(setting, value)
            android.scale = 2.5
            android.drag(100, 200, 100, 40)
            self.assertEqual(sent[-1], "input touchscreen swipe 250 500 250 100 1280")
            sent.clear()
            android.restore()
        # After a size the display turns once; what counts is the last thing each setting was told.
        self.assertIn("settings put system user_rotation 1", sent)
        last = {command.rsplit(" ", 1)[0]: command for command in sent}
        self.assertEqual(set(last.values()), {
            "settings delete system font_scale", "settings put system accelerometer_rotation 1", "settings put system user_rotation 0",
            "cmd uimode night no", "wm density reset", "wm size 900x2000"})
        log.terminate.assert_called_once()

    def test_one_setting_that_cannot_be_put_back_does_not_keep_the_others(self):
        put_back = []
        def set_(setting, _):
            if setting == "size":
                raise RuntimeError("device offline")
            put_back.append(setting)
        platform = mock.Mock(changed=["size", "density"], set=set_)
        with contextlib.redirect_stdout(io.StringIO()):
            platforms.restore_all(platform)
        self.assertEqual(put_back, ["density"])


class Faults(unittest.TestCase):
    def test_every_old_defect_can_still_be_put_back(self):
        root = os.path.join(HERE, "..", "..")
        for name in ("touch", "font-scale", "density", "nested", "stale-viewport", "scroll-callback", "nested-borrow", "dropped-event", "jni-export"):
            with self.subTest(name):
                patch = os.path.join(HERE, "faults", f"{name}.patch")
                done = subprocess.run(["git", "apply", "--check", patch], cwd=root, capture_output=True, text=True)
                self.assertEqual(done.returncode, 0, done.stderr)


if __name__ == "__main__":
    unittest.main()
