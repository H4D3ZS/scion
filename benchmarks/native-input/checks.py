"""What a report of the native input app must say. No device and no browser: only data in, checks out."""

import os
import struct
import sys
import zlib

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "motion"))
from collect import WORD, parse  # noqa: E402  (the same log lines, so the same parser)

STATUSES = ("pass", "fail", "not_run")
INPUTS = ("native", "synthetic")

# What examples/native-input/src/pages.rs builds, in points.
BOX = 72.0
CELLS = 6
CELL_MIN = 150.0
CELL_GAP = 8.0
SPLIT_AT = 600.0
PADDED = 16.0
SIZES = {"size_12": 12.0, "size_17": 17.0, "size_28": 28.0, "size_40": 40.0}
FONTS = {**SIZES, "padded": 16.0, "hidden": 16.0, "label": 16.0, "toggle": 16.0}
CLASSES = ((600.0, "Compact"), (840.0, "Medium"), (1200.0, "Expanded"), (1600.0, "Large"))


class Silent(Exception):
    """The app stopped reporting, or never settled."""


def states(lines):
    """The app's reports, oldest first."""
    return [r for r in parse(lines) if r.get("kind") == "state"]


def whole(lines):
    """How many of `lines` can be parsed: a line split into parts may still be missing its end."""
    return next((i for i in range(len(lines), 0, -1) if f"{WORD}+ " not in lines[i - 1]), 0)


def same(a, b):
    """Whether two reports say the same about the app."""
    return {**a, "seq": 0} == {**b, "seq": 0}


def settled(reports, after):
    """The latest report once the app is at rest, or None.

    A report can be on its way while the input is sent, so the first two after it prove nothing.
    """
    if len(reports) < 2 or reports[-1]["seq"] < after + 3:
        return None
    return reports[-1] if same(reports[-1], reports[-2]) else None


def check(what, ok, got=None):
    """One thing that must hold, and what was seen."""
    return {"what": what, "ok": bool(ok), "got": got}


def scroll(state, role="scroller"):
    """The native scroll offset of `role`."""
    view = state["views"].get(role) or {}
    if view.get("scroll") is None:
        raise KeyError(f"{role} reported no native scroll offset")
    return view["scroll"][0], view["scroll"][1]


def moved(what, before, after, wanted, slack, role="scroller", axis=1):
    """The offset of `role` grew by about `wanted` points: `slack` is the allowed (low, high) ratio."""
    by = scroll(after, role)[axis] - scroll(before, role)[axis]
    low, high = sorted((wanted * slack[0], wanted * slack[1]))
    return check(f"{what}: {role} scrolls about {wanted:g} points", low <= by <= high, round(by, 2))


def still(what, before, after, role="scroller"):
    """The offset of `role` did not change."""
    a, b = scroll(before, role), scroll(after, role)
    return check(f"{what}: {role} stays where it is", max(abs(a[0] - b[0]), abs(a[1] - b[1])) <= 1.0, [a, b])


def taps(what, before, after, **wanted):
    """Exactly these taps arrived, and no other."""
    got = {name: after["taps"][name] - before["taps"][name] for name in after["taps"]}
    return check(f"{what}: taps {wanted or 'none'}", got == {name: wanted.get(name, 0) for name in got}, got)


def text_checks(state):
    """Every text is drawn at its size times the system's, and fits the box layout gave it."""
    scale, pixel = state["viewport"]["font_scale"], 1.0 / state["os_scale"]
    out = []
    for role, view in sorted(state["views"].items()):
        text = view.get("text")
        if role not in FONTS or text is None:
            continue
        font, needed_width, needed_height = text
        wanted, (_, _, width, height) = FONTS[role] * scale, view["window"]
        out.append(check(f"{role} is drawn at {wanted:.4g} points", abs(font - wanted) <= max(0.3, wanted * 0.02), font))
        # Up to two pixels: the box is snapped to the pixel grid, and so is the platform's measurement.
        room = 2 * pixel + 0.05
        # Android fits words into a line one by one, and the whole line can then measure a little more:
        # 928.8 pixels were seen in 926, with nothing cut off.
        wide = room + width * 0.005
        # The iOS and Android measurers round a height up to a whole point, and the grid adds a pixel.
        spare = 1.0 + pixel + 0.05
        if role == "hidden" and view["seen"] is None:
            continue
        out.append(check(f"{role} is not clipped", needed_height <= height + room and needed_width <= width + wide,
                         {"needs": [needed_width, needed_height], "has": [width, height]}))
        # A button may be taller than its label.
        if role != "toggle":
            out.append(check(f"{role} has no room left over", height - needed_height <= spare,
                             {"needs": needed_height, "has": height}))
    if state["page"] == "text":
        measured = {c["what"].split()[0] for c in out}
        missing = sorted({*SIZES, "padded", "toggle"} - measured)
        out.append(check("every text on the page was measured", not missing, missing))
    return out


def fonts_grew(before, after):
    """Every text is drawn larger than before."""
    out = []
    for role in sorted({*SIZES, "padded", "toggle"}):
        a, b = (((s["views"].get(role) or {}).get("text") or [0.0])[0] for s in (before, after))
        out.append(check(f"{role} grows with the system text size", b > a > 0.0, [a, b]))
    return out


def width_class(width):
    """The name of the width class of `width` points."""
    return next((name for limit, name in CLASSES if width < limit), "ExtraLarge")


def layout_checks(state):
    """The layout page has the shape its width asks for, and a fixed size is that size on screen."""
    views, viewport, pixel = state["views"], state["viewport"], 1.0 / state["os_scale"]
    box = lambda role: views[role]["window"]
    near = lambda a, b: abs(a - b) <= pixel + 0.05
    cells = [box(f"cell_{i}") for i in range(CELLS)]
    columns = sum(near(cell[1], cells[0][1]) for cell in cells)
    fit = max(1, min(CELLS, int((box("grid")[2] + CELL_GAP + 0.5) // (CELL_MIN + CELL_GAP))))
    beside = near(box("half_a")[1], box("half_b")[1])
    left, _, right, _ = viewport["safe"]
    inside = viewport["width"] - left - right
    return [
        check("the page is as wide as the window the app was told about", abs(box("scroller")[2] - inside) <= 2 * pixel + 0.05,
              [box("scroller")[2], inside]),
        check(f"the width class is {width_class(viewport['width'])}", state["width_class"] == width_class(viewport["width"]), state["width_class"]),
        check(f"the grid has {fit} columns", columns == fit, columns),
        check(f"the halves are {'side by side' if viewport['width'] >= SPLIT_AT else 'stacked'}", beside == (viewport["width"] >= SPLIT_AT), beside),
        check(f"the fixed box is {BOX:g} points", near(box("box")[2], BOX) and near(box("box")[3], BOX), box("box")[2:]),
    ]


def hidden_check(state, shown):
    """The hidden text counts as visible only when it is."""
    seen = state["views"]["hidden"]["seen"]
    return check(f"the hidden text is {'visible' if shown else 'not visible'}", (seen is not None) == shown, seen)


def came_back(before, after):
    """The app is what it was, apart from the lifecycle events of the trip and the count of scrolls it took."""
    keep = lambda s: {k: v for k, v in s.items() if k not in ("seq", "lifecycle", "scrolls")}
    a, b = keep(before), keep(after)
    changed = [k for k in a if a[k] != b.get(k)]
    if "views" in changed:
        roles = {**a["views"], **b["views"]}
        changed += [r for r in roles if a["views"].get(r) != b["views"].get(r)]
    return check("the app reports exactly what it did at first", not changed, changed)


# --- screenshots -------------------------------------------------------------------------------

def decode_png(data):
    """(width, height, bytes per pixel, rows) of an 8-bit PNG without interlacing."""
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError("not a PNG")
    at, packed, header = 8, b"", None
    while at < len(data):
        size, kind = struct.unpack(">I4s", data[at:at + 8])
        body = data[at + 8:at + 8 + size]
        if kind == b"IHDR":
            header = struct.unpack(">IIBBBBB", body)
        elif kind == b"IDAT":
            packed += body
        at += size + 12
    width, height, depth, color, _, _, interlace = header
    if depth != 8 or interlace or color not in (0, 2, 4, 6):
        raise ValueError(f"unsupported PNG: depth {depth}, color {color}, interlace {interlace}")
    bpp = {0: 1, 2: 3, 4: 2, 6: 4}[color]
    raw, stride = zlib.decompress(packed), width * bpp
    rows, last = [], bytearray(stride)
    for y in range(height):
        start = y * (stride + 1)
        filter_, row = raw[start], bytearray(raw[start + 1:start + 1 + stride])
        if filter_ == 1:
            for i in range(bpp, stride):
                row[i] = (row[i] + row[i - bpp]) & 255
        elif filter_ == 2:
            row = bytearray((a + b) & 255 for a, b in zip(row, last))
        elif filter_ == 3:
            for i in range(stride):
                row[i] = (row[i] + (((row[i - bpp] if i >= bpp else 0) + last[i]) >> 1)) & 255
        elif filter_ == 4:
            for i in range(stride):
                a, b, c = (row[i - bpp] if i >= bpp else 0), last[i], (last[i - bpp] if i >= bpp else 0)
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                row[i] = (row[i] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
        rows.append(row)
        last = row
    return width, height, bpp, rows


def pixels_differ(first, second, mask_top=0, bottom=None):
    """How many pixels below the first `mask_top` rows, and above row `bottom`, differ. -1 for another size."""
    if first == second:
        return 0
    a, b = decode_png(first), decode_png(second)
    if a[:3] != b[:3]:
        return -1
    bpp = a[2]
    return sum(
        sum(ra[i:i + bpp] != rb[i:i + bpp] for i in range(0, len(ra), bpp))
        for ra, rb in zip(a[3][mask_top:bottom], b[3][mask_top:bottom]) if ra != rb
    )


def screenshot_check(first, second, state, status_bar=True):
    """The screen is the same pixel for pixel, the status bar excepted: its clock moves on."""
    mask = round(state["viewport"]["safe"][1] * state["os_scale"]) if status_bar else 0
    differ = pixels_differ(first, second, mask)
    return check("the screenshot equals the first one" + (f", the top {mask} rows left out (status bar)" if mask else ""), differ == 0, differ)


def kept_inside(first, second, state, status_bar=True, origin_y=0.0):
    """Scrolling changes no pixel above the scroller: what leaves it is not drawn over what is next to it.

    `origin_y` is where the screenshot begins, in the points the app's rects use (the web shell's app sits
    below a toolbar, and its screenshots hold the app alone).
    """
    top = round(state["viewport"]["safe"][1] * state["os_scale"]) if status_bar else 0
    bottom = round((state["views"]["scroller"]["window"][1] - origin_y) * state["os_scale"])
    differ = pixels_differ(first, second, top, bottom)
    return check(f"rows {top} to {bottom}, above the scroller, stay as they are", bottom > top and differ == 0, differ)


# --- results -----------------------------------------------------------------------------------

def result(name, input_, checks=(), reason=None):
    """One scenario's outcome. Without a check it did not pass, whatever happened."""
    if input_ not in INPUTS:
        raise ValueError(f"unknown input {input_!r}")
    checks = list(checks)
    if reason is not None and not checks:
        status = "not_run"
    elif reason is not None or not checks or not all(c["ok"] for c in checks):
        status = "fail"
    else:
        status = "pass"
    return {"name": name, "input": input_, "status": status, "reason": reason, "checks": checks}


def summary(results):
    """Counts by kind of input. Synthetic input says nothing about native touch routing."""
    return {
        kind: {status: sum(r["input"] == kind and r["status"] == status for r in results) for status in STATUSES}
        for kind in INPUTS
    }


def reasons(results):
    """Why the run is not a pass, one line for each scenario that failed. Empty also needs a native pass."""
    out = [
        f"{r['name']}: " + "; ".join([*(f"{c['what']} (got {c['got']})" for c in r["checks"] if not c["ok"]), *([r["reason"]] if r["reason"] else [])])
        for r in results if r["status"] == "fail"
    ]
    if not summary(results)["native"]["pass"]:
        out.append("no scenario passed with native input")
    return out
