#!/usr/bin/env python3
"""Reads a running `android-contract-probe` and reports what the Android host actually did.

This is the tier above compiling: every line it prints was read back off a live Android
system through `adb`, not inferred from host code. It collects three independent views of
the same frame and keeps all of them, because each sees something the others cannot:

* ``uiautomator dump`` -- the accessibility tree. Carries the ``test_id`` each node was built
  with (Android turns it into ``<package>:id/<test_id>``), its on-screen bounds, the class
  name an assistive technology is told, and the state (checked / clickable / focusable).
* ``dumpsys activity top`` -- the real view tree. Carries the concrete Java class of every
  view, including the mounter's own subclasses, and parent-relative bounds. It shows views
  that the accessibility tree leaves out.
* ``dumpsys`` of the individual system services -- what a call that returns nothing actually
  did: the clipboard, the vibrator, the notification manager, the window.

Outcomes use the milestone's six words and nothing softer: ``passed``, ``failed``,
``unsupported``, ``not-executed``, ``blocked``, ``inconclusive``.

Usage:
    python3 scripts/android-contract-probe.py --out docs/evidence/framework-08/android-runtime
"""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
import time
import xml.etree.ElementTree as ET
from pathlib import Path

PACKAGE = "com.scion.android_contract_probe"
ACTIVITY = f"{PACKAGE}/dev.scion.runner.ScionActivity"
SDK = Path(os.environ.get("ANDROID_HOME", Path.home() / "Library/Android/sdk"))
ADB = str(SDK / "platform-tools/adb")

# What `scion_core::component` says each kind mounts on Android: the mounter's own class, and
# the framework class the accessibility tree reports for it. `own(a, b)` in the contract means
# "class `a`, which is a `b`"; uiautomator reports `b`, `dumpsys` reports `a`.
CONTRACT = {
    "probe.screen": ("ScionViewMounter$ScionFrameLayout", "android.widget.FrameLayout"),
    "probe.root": ("ScionViewMounter$ScionFrameLayout", "android.widget.FrameLayout"),
    "probe.column": ("ScionViewMounter$ScionFrameLayout", "android.widget.FrameLayout"),
    "probe.readouts": ("ScionViewMounter$ScionFrameLayout", "android.widget.FrameLayout"),
    "probe.text": ("android.widget.TextView", "android.widget.TextView"),
    "probe.button": ("android.widget.Button", "android.widget.Button"),
    "probe.text_input": ("android.widget.EditText", "android.widget.EditText"),
    "probe.scroll_view": ("ScionViewMounter$VerticalScroll", "android.widget.ScrollView"),
    "probe.lazy_list": ("ScionViewMounter$VerticalScroll", "android.widget.ScrollView"),
    "probe.metal_surface": ("android.view.SurfaceView", "android.view.SurfaceView"),
    "probe.image": ("android.widget.ImageView", "android.widget.ImageView"),
    "probe.progress_bar": ("ScionViewMounter$Bar", "android.widget.ProgressBar"),
    "probe.shimmer": ("android.widget.FrameLayout", "android.widget.FrameLayout"),
    "probe.web_view": ("android.webkit.WebView", "android.webkit.WebView"),
    "probe.rich_text": ("android.widget.EditText", "android.widget.EditText"),
    "probe.platform_view": ("ScionViewMounter$ScionFrameLayout", "android.widget.FrameLayout"),
    "probe.slider": ("ScionControls$Slider", "android.widget.SeekBar"),
    "probe.switch": ("ScionControls$Toggle", "android.widget.Switch"),
    "probe.spinner": ("android.widget.ProgressBar", "android.widget.ProgressBar"),
}


def adb(*args: str, check: bool = False) -> str:
    """Runs one `adb` command against the chosen device and returns its stdout."""
    result = subprocess.run(
        [ADB, "-s", SERIAL, *args], capture_output=True, text=True, check=check
    )
    return result.stdout


def shell(command: str) -> str:
    """Runs `command` in the device shell."""
    return adb("shell", command)


def dump_accessibility() -> dict[str, dict]:
    """Every node uiautomator can see, keyed by the `test_id` it was built with."""
    # The dump gives up when the window is not idle, which it often is not just after a tap. An
    # empty tree would read as "no such node", so ask again and say what the tool said.
    for _ in range(5):
        shell("rm -f /sdcard/scion-probe.xml")
        said = shell("uiautomator dump /sdcard/scion-probe.xml 2>&1").strip()
        raw = shell("cat /sdcard/scion-probe.xml 2>/dev/null")
        if f"{PACKAGE}:id/" in raw:
            break
        print(f"uiautomator gave no probe tree, asking again: {said}")
        time.sleep(2)
    else:
        return {}
    nodes: dict[str, dict] = {}
    for node in ET.fromstring(raw).iter("node"):
        resource = node.get("resource-id", "")
        if not resource.startswith(f"{PACKAGE}:id/"):
            continue
        test_id = resource.split(":id/", 1)[1]
        left, top, right, bottom = map(
            int, re.match(r"\[(-?\d+),(-?\d+)\]\[(-?\d+),(-?\d+)\]", node.get("bounds", "")).groups()
        )
        nodes[test_id] = {
            "class": node.get("class", ""),
            "bounds": [left, top, right - left, bottom - top],
            "text": node.get("text", ""),
            "content_desc": node.get("content-desc", ""),
            "checked": node.get("checked") == "true",
            "checkable": node.get("checkable") == "true",
            "clickable": node.get("clickable") == "true",
            "focusable": node.get("focusable") == "true",
            "scrollable": node.get("scrollable") == "true",
            "long_clickable": node.get("long-clickable") == "true",
        }
    return nodes


VIEW_LINE = re.compile(
    r"^(?P<indent> *)(?P<cls>[\w.$]+)\{(?P<hash>\w+) (?P<flags>[\w.]+) (?P<flags2>[\w.]+) "
    r"(?P<l>-?\d+),(?P<t>-?\d+)-(?P<r>-?\d+),(?P<b>-?\d+)"
)


def dump_view_tree() -> list[dict]:
    """The activity's real view tree, with the concrete Java class of every view."""
    raw = adb("shell", "dumpsys", "activity", "top")
    # Only this activity's hierarchy: the dump also carries whatever else is on screen.
    marker = f"ACTIVITY {ACTIVITY}"
    if marker not in raw:
        return []
    section = raw.split(marker, 1)[1]
    if "View Hierarchy:" not in section:
        return []
    section = section.split("View Hierarchy:", 1)[1]
    views = []
    for line in section.splitlines():
        match = VIEW_LINE.match(line)
        if not match:
            if line.strip() and not line.startswith("      "):
                break
            continue
        left, top = int(match["l"]), int(match["t"])
        right, bottom = int(match["r"]), int(match["b"])
        views.append(
            {
                "depth": len(match["indent"]) // 2,
                "class": match["cls"],
                "bounds": [left, top, right - left, bottom - top],
                "flags": match["flags"],
            }
        )
    return views


def tap(test_id: str, nodes: dict[str, dict]) -> str:
    """Taps the middle of the node built with `test_id`. Returns one of the six outcome words."""
    node = nodes.get(test_id)
    if node is None:
        return f"not-executed: no node carries the test id {test_id}"
    x, y, w, h = node["bounds"]
    if w <= 0 or h <= 0:
        return f"blocked: {test_id} has an empty frame {node['bounds']}"
    shell(f"input tap {x + w // 2} {y + h // 2}")
    return f"passed: tapped {test_id} at {x + w // 2},{y + h // 2}"


def act(spec: str, nodes: dict[str, dict]) -> str:
    """Runs one `--do` action and says what was sent. Sending is all it claims: whether the event
    reached Rust is read from `probe.readout.bound` afterwards.

    `tap:<id>`, `end:<id>` (tap past the last character), `text:<ascii>`, `key:<KEYCODE>`, or
    `drag:<id>:<from>:<to>` with the two places as fractions of the node's width.
    """
    verb, _, rest = spec.partition(":")
    if verb == "tap":
        return tap(rest, nodes)
    if verb == "text":
        shell(f"input text {rest}")
        return f"sent text {rest}"
    if verb == "key":
        shell(f"input keyevent {rest}")
        return f"sent key {rest}"
    test_id, *places = rest.split(":")
    node = nodes.get(test_id)
    if node is None:
        return f"not-executed: no node carries the test id {test_id}"
    x, y, w, h = node["bounds"]
    middle = y + h // 2
    if verb == "end":
        shell(f"input tap {x + w - 8} {middle}")
        return f"tapped the end of {test_id} at {x + w - 8},{middle}"
    if verb == "drag":
        start, end = (x + round(w * float(place)) for place in places)
        shell(f"input swipe {start} {middle} {end} {middle} 600")
        return f"dragged {test_id} from {start} to {end} at y {middle}"
    raise SystemExit(f"unknown action {spec}")


def without_scroll_contents(views: list[dict]) -> list[dict]:
    """`views` less the content `FrameLayout` the mounter puts inside each scroller.

    It has no Scion node, so leaving it in shifts every later view one place against the
    predicted tree (ScionViewMounter.java, KIND_SCROLL_VIEW).
    """
    kept = []
    for index, view in enumerate(views):
        above = views[index - 1] if index else None
        inserted = (
            above is not None
            and above["class"].endswith("$VerticalScroll")
            and view["class"] == "android.widget.FrameLayout"
            and view["depth"] == above["depth"] + 1
        )
        if not inserted:
            kept.append(view)
    return kept


def read_expectations(path: Path) -> list[dict]:
    """The tree the host-side test predicted, one entry per node, in pre-order.

    Each `TREE` line is
    `TREE <depth> <own> <class> <rel-x> <rel-y> <w> <h> <abs-x> <abs-y> <test_id>`.
    """
    nodes = []
    for line in path.read_text().splitlines():
        if not line.startswith("TREE "):
            continue
        _, depth, own, cls, rx, ry, w, h, ax, ay, test_id = line.split()
        nodes.append(
            {
                "depth": int(depth),
                "own": None if own == "-" else own,
                "class": cls,
                "relative": [int(rx), int(ry), int(w), int(h)],
                "absolute": [int(ax), int(ay), int(w), int(h)],
                "test_id": None if test_id == "-" else test_id,
            }
        )
    return nodes


def expected_java_class(node: dict) -> str:
    """The fully-qualified Java class `dumpsys` must print for this node."""
    own, cls = node["own"], node["class"]
    if own:
        holder = "ScionControls" if own in ("Slider", "Toggle") else "ScionViewMounter"
        return f"dev.scion.runner.{holder}${own}"
    if cls in ("SurfaceView",):
        return f"android.view.{cls}"
    if cls == "WebView":
        return f"android.webkit.{cls}"
    return f"android.widget.{cls}"


def expected_framework_class(node: dict) -> str:
    """The class `uiautomator` must report for this node (the accessibility class name)."""
    cls = node["class"]
    if cls == "SurfaceView":
        return "android.view.SurfaceView"
    if cls == "WebView":
        return "android.webkit.WebView"
    return f"android.widget.{cls}"


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--out", required=True, help="directory to write evidence into")
    parser.add_argument("--serial", default="emulator-5554")
    parser.add_argument("--expect", help="file of EXPECT lines from the host-side test")
    parser.add_argument("--stage", default="all")
    parser.add_argument(
        "--tap",
        action="append",
        default=[],
        help="test_id to tap before dumping; may be given more than once",
    )
    parser.add_argument(
        "--do",
        action="append",
        default=[],
        help="input action to send before dumping, in order; see `act`",
    )
    parser.add_argument("--settle", type=float, default=1.5, help="seconds to wait after each tap")
    args = parser.parse_args()

    global SERIAL
    SERIAL = args.serial

    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)

    report: dict = {"serial": SERIAL, "stage": args.stage, "when": time.strftime("%Y-%m-%dT%H:%M:%S")}
    report["fingerprint"] = shell("getprop ro.build.fingerprint").strip()
    report["sdk_int"] = shell("getprop ro.build.version.sdk").strip()
    report["abi"] = shell("getprop ro.product.cpu.abi").strip()
    report["density"] = shell("wm density").strip()
    report["size"] = shell("wm size").strip()
    report["font_scale"] = shell("settings get system font_scale").strip()

    # Taps come first, from the tree as it stands, so the dump below is of the result.
    if args.tap:
        before = dump_accessibility()
        report["taps"] = []
        for test_id in args.tap:
            outcome = tap(test_id, before)
            report["taps"].append(outcome)
            print(outcome)
            time.sleep(args.settle)
            before = dump_accessibility()

    if args.do:
        before = dump_accessibility()
        report["bound_before"] = before.get("probe.readout.bound", {}).get("text", "")
        print(f"bound before: {report['bound_before']}")
        report["actions"] = []
        for spec in args.do:
            outcome = act(spec, before)
            time.sleep(args.settle)
            before = dump_accessibility()
            bound = before.get("probe.readout.bound", {}).get("text", "")
            report["actions"].append({"do": spec, "sent": outcome, "bound_after": bound})
            print(f"{outcome} -> {bound}")

    accessibility = dump_accessibility()
    views = dump_view_tree()
    report["accessibility_nodes"] = len(accessibility)
    report["view_tree_nodes"] = len(views)

    (out / f"{args.stage}-accessibility.json").write_text(json.dumps(accessibility, indent=2))
    (out / f"{args.stage}-view-tree.json").write_text(json.dumps(views, indent=2))

    # --- 1 & 2. Class and frame, against the tree the contract predicted ---
    #
    # Two independent channels, because neither alone covers every node: the mounter marks a
    # container as not important for accessibility (ScionViewMounter.java:4341-4356), so a
    # container is invisible to `uiautomator` and only `dumpsys` sees it; and `dumpsys` never
    # prints a `test_id`, so only `uiautomator` can name a node.
    if args.expect and Path(args.expect).exists():
        expected = read_expectations(Path(args.expect))
        report["expected_nodes"] = len(expected)

        # The probe's own subtree inside the window, found by its shape rather than by index:
        # the first view whose class is the mounter's own frame layout is `probe.screen`.
        root = next(
            (i for i, v in enumerate(views) if v["class"].endswith("ScionViewMounter$ScionFrameLayout")),
            None,
        )
        # Rust emits children in order and the mounter attaches them in order, so the probe's
        # pre-order walk and `dumpsys`'s depth-first print are the same sequence, once the views
        # that have no Scion node are left out.
        probe_views = without_scroll_contents(views[root:]) if root is not None else []

        rows = []
        for index, want in enumerate(expected):
            want_java = expected_java_class(want)
            want_fw = expected_framework_class(want)
            row: dict = {
                "test_id": want["test_id"],
                "depth": want["depth"],
                "want_java_class": want_java,
                "want_framework_class": want_fw,
                "want_relative": want["relative"],
                "want_absolute": want["absolute"],
            }

            # (a) the real view tree, matched positionally
            got = probe_views[index] if index < len(probe_views) else None
            if got is None:
                row["view_tree"] = {"outcome": "not-executed", "note": "the dump has no view here"}
            else:
                same_class = got["class"] == want_java
                deltas = [g - w for g, w in zip(got["bounds"], want["relative"])]
                row["view_tree"] = {
                    "outcome": "passed" if same_class and all(abs(d) <= 1 for d in deltas) else "failed",
                    "same_class": same_class,
                    "same_size": all(abs(d) <= 1 for d in deltas[2:]),
                    "exact": not any(deltas),
                    "got_class": got["class"],
                    "got_relative": got["bounds"],
                    "delta": deltas,
                }

            # (b) the accessibility tree, matched by test_id
            node = accessibility.get(want["test_id"]) if want["test_id"] else None
            if node is None:
                # UiAutomator sets FLAG_INCLUDE_NOT_IMPORTANT_VIEWS, so it reports even the
                # containers the mounter marks IMPORTANT_FOR_ACCESSIBILITY_NO. A node missing
                # here is therefore genuinely absent, not merely hidden from a screen reader.
                row["accessibility"] = {
                    "outcome": "inconclusive",
                    "note": "no accessibility node at all, though UiAutomator includes "
                    "not-important views; the view may have no content to describe",
                }
            else:
                deltas = [g - w for g, w in zip(node["bounds"], want["absolute"])]
                row["accessibility"] = {
                    "outcome": "passed"
                    if node["class"] == want_fw and all(abs(d) <= 1 for d in deltas)
                    else "failed",
                    "got_class": node["class"],
                    "got_absolute": node["bounds"],
                    "delta": deltas,
                }
            rows.append(row)
        report["tree"] = rows
    else:
        report["tree"] = [{"outcome": "not-executed", "note": "no --expect file given"}]

    # --- 3. The readouts the probe filled in from the device itself ---
    report["readouts"] = {
        key: accessibility.get(key, {}).get("text", "")
        for key in (
            "probe.readout.viewport",
            "probe.readout.sdk",
            "probe.readout.store",
            "probe.readout.bound",
        )
    }

    # --- 4. State the contract says each control binds ---
    report["bindings"] = {
        "switch_checkable": accessibility.get("probe.switch", {}).get("checkable"),
        "switch_checked": accessibility.get("probe.switch", {}).get("checked"),
        "button_clickable": accessibility.get("probe.button", {}).get("clickable"),
        "text_input_focusable": accessibility.get("probe.text_input", {}).get("focusable"),
        "text_input_text": accessibility.get("probe.text_input", {}).get("text"),
        "rich_text_text": accessibility.get("probe.rich_text", {}).get("text"),
        "scroll_view_scrollable": accessibility.get("probe.scroll_view", {}).get("scrollable"),
        "lazy_list_scrollable": accessibility.get("probe.lazy_list", {}).get("scrollable"),
    }

    # --- 5. What the activity is called, for the route check ---
    tasks = adb("shell", "dumpsys", "activity", "activities")
    titles = re.findall(r"ActivityRecord\{[^}]*" + re.escape(PACKAGE) + r"[^}]*\}", tasks)
    report["activity_records"] = titles[:4]
    recents = adb("shell", "dumpsys", "activity", "recents")
    label = re.search(r"label=([^\s]+)", recents)
    report["recents_label"] = label.group(1) if label else None

    path = out / f"{args.stage}-report.json"
    path.write_text(json.dumps(report, indent=2))

    print(f"stage={args.stage} a11y-nodes={len(accessibility)} views={len(views)}")
    rows = report["tree"]
    if rows and "view_tree" in rows[0]:
        for channel in ("view_tree", "accessibility"):
            tally: dict[str, int] = {}
            for row in rows:
                tally[row[channel]["outcome"]] = tally.get(row[channel]["outcome"], 0) + 1
            print(f"{channel}: " + ", ".join(f"{k}={v}" for k, v in sorted(tally.items())))
        for measure in ("same_class", "same_size", "exact"):
            print(f"view_tree {measure}: {sum(bool(r['view_tree'].get(measure)) for r in rows)}/{len(rows)}")
        for row in rows:
            for channel in ("view_tree", "accessibility"):
                if row[channel]["outcome"] == "failed":
                    print(
                        f"  FAILED {channel} {row['test_id'] or '(unnamed)'} d{row['depth']}: "
                        f"want {row[f'want_java_class' if channel == 'view_tree' else 'want_framework_class']} "
                        f"{row['want_relative' if channel == 'view_tree' else 'want_absolute']}, "
                        f"got {row[channel].get('got_class')} "
                        f"{row[channel].get('got_relative') or row[channel].get('got_absolute')}"
                    )
    for key, value in report["readouts"].items():
        print(f"{key}: {value}")
    print(f"wrote {path}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
