#!/usr/bin/env python3
"""Runs the workloads of `app/`, keeps every raw frame, and says what the numbers may be used for.

    perf.py host    --out results/<name>.json [--runs 7] [--seconds 6] [--only pair_switch,...]
    perf.py android --apk scion-perf.apk --out results/<name>.json [--serial S] [--agent-device "CMD"]
    perf.py startup --apk scion-perf.apk --out results/<name>.json [--serial S] [--runs 10]
    perf.py ios     --out results/<name>.json --model iPhone17,1 --os 26.2 run1.log run2.log ...
    perf.py report  results/<name>.json
    perf.py verify  results/*.json
    perf.py whatis  [--serial S]         prints the class of an Android system
    perf.py source                       prints the commit, and what differs from it, for a build to carry

The class of evidence (host, emulator, simulator, device) is worked out from what the system under test
says about itself, by the app and again here. There is no option to set it. It is part of the name of every
metric, so a row that is copied out of a report still says where it was measured. See README.md.
"""

import argparse
import atexit
import datetime
import gzip
import hashlib
import json
import math
import os
import pathlib
import re
import shlex
import statistics
import subprocess
import sys
import time
import tomllib
import zipfile

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent.parent
PREFIX = "SCION_PERF "
PACKAGE = "dev.scion.perf"
ACTIVITY = f"{PACKAGE}/dev.scion.runner.ScionActivity"
CLASSES = ("host", "emulator", "simulator", "device")
SCREENS = ("emulator", "simulator", "device")
ANDROID_FACTS = ("ro.kernel.qemu", "ro.boot.qemu", "ro.hardware", "ro.product.model", "ro.product.manufacturer",
                 "ro.build.fingerprint", "ro.build.version.sdk")
MIN_RUNS = 5
# What each kind of report is meant to hold. `unmeasured` names whatever is missing.
EXPECTED = {
    "frames": ("refresh_hz", "interval_ms.p50", "interval_ms.p95", "interval_ms.p99", "missed_pct", "work_ms.p95", "layout_ms.p95",
               "mount_ms.p95", "motion_ms.p95", "ui_cpu_ms_per_s", "ui_cpu_ms.p95", "ui_cpu_ms.p99", "ui_waited_ms",
               "input_to_vsync_ms.p95", "window_frame_ms.p95", "hwui.frame_ms.p95", "hwui.frame_ms.p99", "hwui.gpu_ms.p95",
               "cpu_pct_of_core", "heap_growth_mb", "pss_mb", "thermal_status", "startup_ms"),
    "frame work": ("cpu_us.p50", "cpu_us.p95", "cpu_us.p99", "cpu_us_when_ops.p50", "cpu_us_when_ops.p95", "wall_us.p95", "ops",
                   "wire_bytes", "mount.cpu_us", "mount.nodes"),
    "start-up": ("total_ms",),
}
# Above this many runnable threads for each core the machine under the numbers was doing something else.
BUSY = 0.5


class Refused(Exception):
    """The input cannot be turned into a number that means what it would seem to mean."""


# ---- Evidence ----

def android_class(p):
    """The class of an Android system from its properties; the twin of `evidence.rs`."""
    model, fingerprint = p.get("ro.product.model", ""), p.get("ro.build.fingerprint", "")
    if "1" in (p.get("ro.kernel.qemu"), p.get("ro.boot.qemu")):
        return "emulator"
    if any(h in p.get("ro.hardware", "") for h in ("ranchu", "goldfish", "cutf_cvm", "vsoc")):
        return "emulator"
    names = ("sdk_gphone", "sdk_phone", "generic", "emulator", "emu64", "vsoc")
    if any(n in fingerprint or n in model.lower() for n in names) or "Android SDK built for" in model:
        return "emulator"
    return "device" if model and fingerprint else "unknown"


def derive_class(facts):
    """The class that `facts` allow, whatever a report says its class is."""
    system = facts.get("os")
    if system == "android":
        return android_class(facts.get("properties", {}))
    if system == "ios":
        return "simulator" if facts.get("simulator_target", True) else "device"
    return "host" if system in ("macos", "linux", "windows") else "unknown"


# ---- Arithmetic ----

def percentile(values, q):
    """Nearest rank, as in `scion_core::devtools`."""
    values = sorted(values)
    return values[min(len(values), max(1, math.ceil(q * len(values)))) - 1] if values else None


def tail(name, values, scale=1.0, qs=(50, 95, 99)):
    """P50, P95 and P99. A percentile with fewer than one sample beyond it is the maximum under another
    name, so P99 needs 100 samples and P95 needs 20."""
    return {f"{name}.p{q}": round(percentile(values, q / 100) * scale, 4)
            for q in qs if len(values) * (100 - q) >= 100}


def display_metrics(columns, rows):
    """What one window of raw frames says. Only frames with an interval count: the first one after an idle
    stop has none, and its work is not a frame time."""
    at = {name: i for i, name in enumerate(columns)}
    get = lambda name, r: r[at[name]]
    shown = [r for r in rows if get("interval_us", r) > 0 and get("budget_us", r) > 0]
    if not shown:
        raise Refused("no frame has an interval")
    intervals = [get("interval_us", r) for r in shown]
    missed = [max(0, round(get("interval_us", r) / get("budget_us", r)) - 1) for r in shown]
    stages = ("state_us", "layout_us", "encode_us", "mount_us", "motion_us")
    work = [w for w in (sum(get(s, r) for s in stages) for r in shown) if w]
    hz = [1e6 / get("budget_us", r) for r in shown]
    out = {
        "refresh_hz": round(statistics.median(hz), 1),
        "refresh_hz_min": round(min(hz), 1),
        "refresh_hz_max": round(max(hz), 1),
        "frames": len(shown),
        "shown_fps": round(len(shown) / (sum(intervals) / 1e6), 2),
        "late_frames": sum(m > 0 for m in missed),
        "missed_vsyncs": sum(missed),
        "missed_pct": round(100 * sum(missed) / (len(shown) + sum(missed)), 3),
        "worst_interval_ms": max(intervals) / 1000,
        "busy_frames": len(work),
        "ops_per_busy_frame": round(sum(get("ops", r) for r in shown) / max(1, sum(get("ops", r) > 0 for r in shown)), 1),
    }
    if any(get("cpu_permille", r) for r in shown):
        # Weighted by time: Android counts CPU time in 10 ms ticks, so one frame reads 0 or 600.
        out["cpu_pct_of_core"] = round(sum(get("cpu_permille", r) * get("interval_us", r) for r in shown) / sum(intervals) / 10, 1)
    out |= tail("interval_ms", intervals, 1e-3) | tail("work_ms", work, 1e-3)
    for stage in stages:
        out |= tail(stage.replace("_us", "_ms"), [get(stage, r) for r in shown if get(stage, r)], 1e-3)
    out |= tail("window_frame_ms", [get("hw_total_us", r) for r in shown if get("hw_total_us", r)], 1e-3)
    out |= tail("input_to_vsync_ms", [get("input_us", r) for r in shown if get("input_us", r)], 1e-3)
    heap = [get("heap_bytes", r) for r in shown if get("heap_bytes", r)]
    if len(heap) >= 20:
        tenth = len(heap) // 10
        first, last = statistics.median(heap[:tenth]), statistics.median(heap[-tenth:])
        out["heap_mb"] = round(last / 2**20, 2)
        out["heap_growth_mb"] = round((last - first) / 2**20, 2)
    return out


def ui_metrics(used, waited_ms, seconds):
    """CPU time of the UI thread between its frames. Scion's work and the platform's measure, layout and draw
    are in it, in every window. Time spent waiting for a core is not, nor is the render thread.

    It explains an interval and never stands in for one. See "Two clocks" in README.md."""
    out = tail("ui_cpu_ms", used, 1e-3)
    if used:
        # For two arms: the same work spread over fewer frames costs more in each and the same in all.
        out["ui_cpu_ms_per_s"] = round(sum(used) / 1000 / seconds, 2)
    if waited_ms is not None:
        out["ui_waited_ms"] = round(waited_ms, 1)
    return out


def startup(done):
    """The framework's start-up; it says 0 when it has not measured one."""
    return {"startup_ms": round(done["startup_ms"], 1)} if done.get("startup_ms") else {}


def host_metrics(columns, rows):
    """What one headless run says: microseconds of Rust, and never a frame time."""
    at = {name: i for i, name in enumerate(columns)}
    busy = [r for r in rows if r[at["ops"]] > 0]
    cpu, wall = [r[at["cpu_ns"]] for r in rows], [r[at["wall_ns"]] for r in rows]
    out = {
        "steps": len(rows),
        "steps_with_ops": len(busy),
        "cpu_us.mean": round(sum(cpu) / len(cpu) / 1000, 2),
        "ops": sum(r[at["ops"]] for r in rows),
    }
    if "wire_bytes" in at:
        out["wire_bytes"] = sum(r[at["wire_bytes"]] for r in rows)
        out |= tail("encode_us", [r[at["encode_us"]] for r in busy])
    return (out | tail("cpu_us", cpu, 1e-3) | tail("cpu_us_when_ops", [r[at["cpu_ns"]] for r in busy], 1e-3)
            | tail("wall_us", wall, 1e-3))


def spread(values):
    """Median and range over runs, and the range as a share of the median."""
    middle = statistics.median(values)
    low, high = min(values), max(values)
    return {"median": round(middle, 4), "min": low, "max": high, "runs": len(values),
            "spread_pct": round(100 * (high - low) / abs(middle), 1) if middle else None}


def compare(a, b):
    """Whether `b` differs from `a`. Two ranges that overlap are not a difference, however far apart their
    medians are."""
    if min(a["runs"], b["runs"]) < MIN_RUNS:
        return "too few runs"
    if b["max"] < a["min"]:
        return "lower"
    if b["min"] > a["max"]:
        return "higher"
    return "no difference shown"


# ---- The app's log ----

def parse_log(text):
    """The start line, the raw rows and the done line of the last run in a log."""
    events = []
    for line in text.splitlines():
        at = line.find(PREFIX + "{")
        if at >= 0:
            try:
                events.append(json.JSONDecoder().raw_decode(line[at + len(PREFIX):])[0])
            except ValueError as error:
                raise Refused(f"a line of the log is cut short: {error}") from error
    starts = [i for i, e in enumerate(events) if e.get("event") == "start"]
    if not starts:
        raise Refused("the app printed no start line")
    events = events[starts[-1]:]
    done = next((e for e in events if e.get("event") == "done"), None)
    if done is None:
        raise Refused("the run did not finish")
    rows, used = ([r for e in events if e.get("event") == kind for r in e["rows"]] for kind in ("rows", "ui_cpu_us"))
    return events[0], rows, done | {"ui_cpu_us": used}


def check_run(start, rows, done):
    """Refuses a window with a hole in it, or one that measured something else."""
    if not start.get("optimized"):
        raise Refused("a debug build")
    if not start.get("native", False):
        raise Refused("this host has no such native component: the native arm built the drawn one")
    if len(rows) != done["count"]:
        raise Refused(f"the log holds {len(rows)} of {done['count']} frames")
    if len(done["ui_cpu_us"]) != done["ui_count"]:
        raise Refused("the log lost part of the UI thread's times")
    numbers = [r[0] for r in rows]
    if numbers != list(range(done["first"], done["last"] + 1)):
        raise Refused("frames are missing from the window")
    at = start["columns"].index("vsync_us")
    seconds = (rows[-1][at] - rows[0][at]) / 1e6 if rows else 0
    # The first interval began before the first timestamp and the app waits for the frame that ends the
    # last one, so a run that is only slow covers its window. Refusing slow runs would flatter the rest.
    if seconds + rows[0][start["columns"].index("interval_us")] / 1e6 < 0.9 * start["seconds"]:
        raise Refused(f"frames cover {seconds:.1f} s of {start['seconds']} s: the display stopped")


# ---- Android ----

class Android:
    """A connected Android system, phone or emulator: whichever it is, it says so itself."""

    def __init__(self, serial, agent_device):
        self.adb_path = os.path.join(os.environ.get("ANDROID_HOME", os.path.expanduser("~/Library/Android/sdk")),
                                     "platform-tools", "adb")
        if not serial:
            lines = subprocess.check_output([self.adb_path, "devices"], text=True).splitlines()[1:]
            ready = [line.split()[0] for line in lines if line.endswith("\tdevice")]
            if len(ready) != 1:
                raise Refused(f"name one with --serial: {ready}")
            serial = ready[0]
        self.serial, self.agent = serial, shlex.split(agent_device or "")
        self.facts = {"os": "android", "properties": {p: self.sh("getprop", p).strip() for p in ANDROID_FACTS}}
        renderer = re.search(r"(?m)^GLES: (.*?), OpenGL ES", self.sh("dumpsys", "SurfaceFlinger"))
        self.facts["renderer"] = renderer[1] if renderer else "unknown"

    def adb(self, *args, **kw):
        return subprocess.run([self.adb_path, "-s", self.serial, *args], text=True, capture_output=True, errors="replace",
                              timeout=kw.get("timeout", 60)).stdout

    def sh(self, *args, **kw):
        return self.adb("shell", *args, **kw)

    def launch(self, spec, seconds):
        """Ends the app and starts it on `spec`: through the caller's driver where there is one."""
        extras = ["--es", "scion.bench", f"perf:{spec}", "--es", "scion.bench_seconds", str(seconds), "--ez",
                  "scion.perf_overlay", "false"]
        if not self.agent:
            return self.start("-S", *extras)
        args = [part for extra in extras for part in ("--launch-args", extra)]
        # Its own keyboard would stand in for the system's, which is what the keyboard workload is about.
        self.sh("am", "force-stop", PACKAGE)
        self.touch("open", PACKAGE, "--no-test-ime", "--no-record", *args)

    def start(self, *args):
        return self.sh("am", "start", "-W", *args, "-n", ACTIVITY)

    def touch(self, *args):
        said = subprocess.run([*self.agent, *map(str, args)], text=True, capture_output=True, timeout=90)
        if said.returncode:
            raise Refused(f"the driver could not {args[0]}: {(said.stderr or said.stdout).strip()[:200]}")

    def input(self, workload, seconds):
        """Fingers, for the two workloads that wait for them, for about `seconds`. Returns how often the
        keyboard was seen."""
        width, height = [int(v) for v in re.findall(r"(\d+)x(\d+)", self.sh("wm", "size"))[-1]]
        x, low, high = width // 2, int(height * .75), int(height * .3)
        until, keyboards = time.monotonic() + seconds, 0
        while time.monotonic() < until:
            if workload == "keyboard":
                field = int(height * .17)
                self.touch("press", x, field) if self.agent else self.sh("input", "tap", str(x), str(field))
                time.sleep(0.8)
                keyboards += "mInputShown=true" in self.sh("dumpsys", "input_method")
                self.touch("keyboard", "dismiss") if self.agent else self.sh("input", "keyevent", "111")
                time.sleep(0.8)
            elif self.agent:
                # Each swipe lands on a list that the last one left moving, in the other direction.
                self.touch("swipe", x, low, x, high, "--count", 10, "--pause-ms", 120, "--pattern", "ping-pong",
                           "--no-post-gesture-stabilization")
            else:
                self.sh("input", "swipe", str(x), str(low), str(x), str(high), "80")
                self.sh("input", "swipe", str(x), str(high), str(x), str(low), "80")
        return keyboards

    def check_front(self):
        """Refuses a screen that is not the app's alone."""
        if PACKAGE not in self.sh("sh", "-c", "'dumpsys activity activities | grep topResumedActivity'"):
            raise Refused("another app was in front: someone else is using this device")
        over = re.search(r"Application (Not Responding|Error): \S+", self.sh("dumpsys", "window", "windows"))
        if over:
            raise Refused(f"a system dialog covers the app: {over[0]}")

    def run(self, workload, arm, seconds):
        """One launch of the app, with the OS's own counters over the same window."""
        self.adb("logcat", "-G", "8M")
        if "mWakefulness=Awake" not in self.sh("dumpsys", "power"):
            raise Refused("the screen is off")
        log, reset, os_dump, keyboards = "", False, {}, 0
        thermal = [self.thermal()]
        self.launch(f"{workload}:{arm}", seconds)
        # Only this process: the last lines of the run before may be from the same second.
        pid = self.sh("pidof", PACKAGE).strip()
        if not pid.isdigit():
            raise Refused("the app is not running")
        deadline = time.monotonic() + seconds + 40
        while time.monotonic() < deadline:
            log = self.adb("logcat", "-d", "-v", "raw", "--pid", pid, "-s", "ScionBench")
            if not reset and '"event":"begin"' in log:
                self.sh("dumpsys", "gfxinfo", PACKAGE, "reset")
                reset, began = True, time.monotonic()
                if workload in ("touch_scroll", "keyboard"):
                    keyboards = self.input(workload, seconds - 2)
            if reset and not os_dump and '"event":"end"' in log:
                self.check_front()
                os_dump = {"gfxinfo": self.sh("dumpsys", "gfxinfo", PACKAGE), "meminfo": self.sh("dumpsys", "meminfo", PACKAGE)}
                thermal.append(self.thermal())
            if '"event":"done"' in log:
                break
            # Asking costs the device something, so ask seldom while it is measuring.
            time.sleep(0.25 if not reset or time.monotonic() > began + seconds - 0.5 else 1.0)
        self.sh("am", "force-stop", PACKAGE)
        start, rows, done = parse_log(log)
        check_run(start, rows, done)
        if (start["workload"], start["arm"]) != (workload, arm):
            raise Refused(f"asked for {workload}:{arm} and got {start['workload']}:{start['arm']}")
        if workload == "touch_scroll" and not any(r[start["columns"].index("input_us")] for r in rows):
            raise Refused("no touch reached the app: this measured a screen nobody used")
        if workload == "keyboard" and not keyboards:
            raise Refused("the keyboard was never seen: this measured a screen nobody used")
        if self.facts["properties"] != start["facts"]["properties"]:
            raise Refused("the app and adb describe different systems")
        return start, rows, done, gfxinfo(os_dump.get("gfxinfo", ""), software(self.facts)) | meminfo(os_dump.get("meminfo", "")) | (
            {} if None in thermal else {"thermal_status": max(thermal)})

    def thermal(self):
        """0 is none and 3 is severe; `None` where the system does not say."""
        found = re.search(r"Thermal Status: (\d+)", self.sh("dumpsys", "thermalservice"))
        return int(found[1]) if found else None


def software(facts):
    """Whether what draws is a program on the CPU. An emulator without the host's GPU does this."""
    return any(name in facts.get("renderer", "") for name in ("SwiftShader", "llvmpipe", "Software"))


def gfxinfo(text, no_gpu=False):
    """HWUI's own counters since the reset: every window of the process, down to the buffer swap. The app's
    interval cannot see a slow render thread or a dialog's window. This can."""
    out = {}
    for name, pattern in (("frames", r"Total frames rendered: (\d+)"), ("janky", r"Janky frames: (\d+)"),
                          ("missed_vsync", r"Number Missed Vsync: (\d+)"),
                          ("slow_ui_thread", r"Number Slow UI thread: (\d+)"),
                          ("missed_deadline", r"Number Frame deadline missed: (\d+)")):
        found = re.search(pattern, text)
        if found:
            out[f"hwui.{name}"] = int(found[1])
    # Bucketed by HWUI: whole milliseconds at best.
    kinds = (("hwui.frame_ms", ""),) if no_gpu else (("hwui.frame_ms", ""), ("hwui.gpu_ms", " gpu"))
    for name, prefix in kinds:
        for q in (50, 90, 95, 99):
            found = re.search(rf"(?m)^\s*{q}th{prefix} percentile: (\d+)ms", text)
            if found and out.get("hwui.frames", 0) * (100 - q) >= 100:
                out[f"{name}.p{q}"] = int(found[1])
    if out.get("hwui.frames"):
        out["hwui.janky_pct"] = round(100 * out.get("hwui.janky", 0) / out["hwui.frames"], 2)
    return out


def meminfo(text):
    found = re.search(r"TOTAL PSS:\s+(\d+)", text)
    return {"pss_mb": round(int(found[1]) / 1024, 1)} if found else {}


# ---- Reports ----

def now():
    return datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds")


def sha256(path):
    return hashlib.sha256(pathlib.Path(path).read_bytes()).hexdigest()


def git(*args):
    return subprocess.run(["git", "-C", str(ROOT), *args], capture_output=True, text=True).stdout.strip()


def source():
    """The commit of what is measured, and the files that differ from it. The CLI is not in the app."""
    changed = git("diff", "--name-only", "HEAD", "--", "crates", "templates", "benchmarks/perf/app", ":!crates/scion-cli")
    return git("rev-parse", "HEAD") + ("+" + ",".join(changed.splitlines()) if changed else "")


def measured_tree():
    """What `source` names, without the commits that touch nothing in the app."""
    trees = git("ls-tree", "-r", "HEAD", "--", "crates", "templates", "benchmarks/perf/app", "Cargo.toml")
    return hashlib.sha256("\n".join(line for line in trees.splitlines() if "crates/scion-cli/" not in line).encode()).hexdigest() \
        + source()[64:]


def load():
    return round(os.getloadavg()[0], 2)


def wait_for_quiet(limit_s):
    """Waits until the machine is quiet, for at most `limit_s`; returns the load it settled for."""
    until = time.monotonic() + limit_s
    while load() > BUSY * os.cpu_count() and time.monotonic() < until:
        time.sleep(5)
    return load()


def machine():
    name = subprocess.run(["sysctl", "-n", "machdep.cpu.brand_string", "hw.memsize"], capture_output=True, text=True).stdout.split("\n")
    power = subprocess.run(["pmset", "-g", "batt"], capture_output=True, text=True).stdout
    return {"cpu": name[0], "memory_gb": round(int(name[1] or 0) / 2**30) if len(name) > 1 else None, "cores": os.cpu_count(),
            "on_mains": "AC Power" in power}


def document(kind, facts, binary, built_from, method, runs, refused, cases=()):
    """`built_from` is what the binary says it was built from; `cases` is what was asked for, so that what is missing can be told from what was never tried."""
    android = facts.get("os") == "android" and binary
    return {
        "schema": 1,
        "evidence": derive_class(facts),
        "kind": kind,
        "facts": facts,
        "made": now(),
        "runner": machine(),
        "source": built_from,
        "binary_sha256": sha256(binary) if binary else None,
        "android_runner": apk_runner(binary) if android else None,
        "method": method,
        "refused": refused,
        "runs_on_a_busy_machine": sum(max(r["load"] if isinstance(r["load"], list) else [r["load"]]) > BUSY * os.cpu_count()
                                      for r in runs if "load" in r),
        "runs": runs,
        "cases": sorted(cases),
        "metrics": summarize(derive_class(facts), runs),
        "unmeasured": unmeasured(derive_class(facts), kind, runs),
    }


def summarize(evidence, runs):
    """`workload:arm` to metric to spread. The class is the first word of every metric's name."""
    groups = {}
    for run in runs:
        groups.setdefault(f"{run['workload']}:{run['arm']}" + (f":{run['profile']}" if "profile" in run else ""), []).append(run["metrics"])
    out = {}
    for group, metrics in groups.items():
        names = [n for n in metrics[0] if all(n in m for m in metrics)]
        out[group] = {f"{evidence}.{n}": spread([m[n] for m in metrics]) for n in names}
    return out


def unmeasured(evidence, kind, runs):
    """Every number a report of this kind is meant to have and does not, with how many runs did have it. A
    counter the platform lacks, a percentile with too few samples: it is said, and never left out or zero."""
    groups = {}
    for run in runs:
        groups.setdefault(f"{run['workload']}:{run['arm']}" + (f":{run['profile']}" if "profile" in run else ""), []).append(run["metrics"])
    out = {}
    for group, metrics in groups.items():
        lacking = {f"{evidence}.{n}": f"in {sum(n in m for m in metrics)} of {len(metrics)} runs"
                   for n in EXPECTED[kind] if not all(n in m for m in metrics)}
        if lacking:
            out[group] = lacking
    return out


def apk_runner(apk):
    """The Java runner inside `apk`, by the hash of its classes, and the lock entry it answers to.

    It is read from the APK and not from the tree, which may have changed since the APK was built."""
    with zipfile.ZipFile(apk) as archive:
        dex = hashlib.sha256(archive.read("classes.dex")).hexdigest()
    lock = {k: v for table in [tomllib.loads((ROOT / "scion.lock").read_text())] for t in [table, *(v for v in table.values() if isinstance(v, dict))]
            for k, v in t.items() if k.startswith("android_") and k.endswith("_sha256")}
    if lock.get("android_dex_sha256") != dex:
        raise Refused(f"the runner in {apk} is {dex[:12]} and scion.lock says {str(lock.get('android_dex_sha256'))[:12]}: "
                      "build the APK again, from a tree whose runner and lock agree")
    return lock


def incomplete(runs, cases, wanted, excused=()):
    """The cases with fewer than `wanted` runs. A report is saved without them, and the command fails."""
    counts = {}
    for run in runs:
        case = f"{run['workload']}:{run['arm']}"
        counts[case] = counts.get(case, 0) + 1
    return [f"{case}: {counts.get(case, 0)} of {wanted} runs" for case in cases if counts.get(case, 0) < wanted and case not in excused]


def finish(short):
    for line in short:
        print(f"error: {line}", file=sys.stderr)
    return 1 if short else 0


def save(path, report, raw):
    """The report, and beside it every raw row, compressed."""
    path = pathlib.Path(path)
    if not path.name.startswith(report["evidence"] + "-"):
        path = path.with_name(f"{report['evidence']}-{path.name}")
    path.parent.mkdir(parents=True, exist_ok=True)
    raw_path = path.with_suffix(".raw.json.gz")
    with gzip.GzipFile(raw_path, "wb", mtime=0) as out:
        out.write(json.dumps({"evidence": report["evidence"], "facts": report["facts"], "runs": raw}, separators=(",", ":")).encode())
    report["raw"] = {"file": raw_path.name, "sha256": sha256(raw_path)}
    path.write_text(json.dumps(report, indent=1) + "\n")
    print(f"wrote {path} and {raw_path.name}")
    return path


def problems(report, folder=None):
    """What is wrong with a report as evidence. An empty list is the only pass."""
    out = []
    evidence = report.get("evidence")
    derived = derive_class(report.get("facts", {}))
    if evidence not in CLASSES or evidence != derived:
        out.append(f"it says {evidence!r}, its facts say {derived!r}")
    for group, metrics in report.get("metrics", {}).items():
        for name, value in metrics.items():
            if name.split(".")[0] != evidence:
                out.append(f"{group}: {name} is not marked {evidence}")
            if value["runs"] < MIN_RUNS:
                out.append(f"{group}: {name} rests on {value['runs']} runs, fewer than {MIN_RUNS}")
                break
        if evidence == "host" and any(w in n for n in metrics for w in ("interval", "missed", "hz", "fps", "hwui")):
            out.append(f"{group}: a host has no display, so it cannot have these: {sorted(metrics)}")
    if not report.get("metrics"):
        out.append("it has no metrics")
    if not re.match(r"[0-9a-f]{40}", report.get("source", "")):
        out.append("its binary does not say which commit it was built from")
    if "unmeasured" not in report or report["unmeasured"] != unmeasured(derived, report.get("kind"), report.get("runs", [])):
        out.append("it does not say which numbers it lacks")
    done = {f"{r['workload']}:{r['arm']}" for r in report.get("runs", [])}
    for case in report.get("cases", []):
        if case not in done and not any(reason.startswith(case) for reason in report.get("refused", [])):
            out.append(f"{case} was asked for, and nothing says what became of it")
    if evidence in ("emulator", "device") and report["facts"].get("os") == "android" and not (report.get("android_runner") or {}).get("android_dex_sha256"):
        out.append("it does not say which Android runner mounted the views")
    undated = [r["run"] for r in report.get("runs", []) if not r.get("at")]
    if undated:
        out.append(f"{len(undated)} runs have no date, so nobody can tell what else the machine was doing")
    if evidence == "device" and not (report["facts"].get("model") or report["facts"].get("properties", {}).get("ro.product.model")):
        out.append("a device without a model")
    if report.get("metrics") != summarize(derived, report.get("runs", [])):
        out.append("the summary does not follow from the runs")
    if folder is not None:
        raw = pathlib.Path(folder) / report.get("raw", {}).get("file", "missing")
        if not raw.exists() or sha256(raw) != report["raw"]["sha256"]:
            out.append("the raw frames are missing or are not the ones the report was made from")
        else:
            rows = json.loads(gzip.decompress(raw.read_bytes()))
            if derive_class(rows["facts"]) != evidence:
                out.append("the raw frames come from another class of machine")
            for run, frames in zip(report["runs"], rows["runs"], strict=False):
                if frames.get("rows") is None:
                    continue
                again = (host_metrics if evidence == "host" else display_metrics)(frames["columns"], frames["rows"])
                if "ui_cpu_us" in frames:
                    again |= ui_metrics(frames["ui_cpu_us"], frames["ui_waited_ms"], frames["seconds"])
                if any(run["metrics"].get(n) != v for n, v in again.items()):
                    out.append(f"{run['workload']}:{run['arm']} run {run['run']}: its metrics do not follow from its frames")
    return out


def targets(report):
    """The 60 fps and the 90/120 Hz target, which only a phone can meet or miss."""
    if report["evidence"] != "device":
        return [f"60 fps and 90/120 Hz targets: NOT ASSESSED. This is {report['evidence']} evidence."]
    out = []
    for group, m in report["metrics"].items():
        if "device.missed_pct" not in m:
            continue
        hz, missed = m["device.refresh_hz"], m["device.missed_pct"]
        ok = missed["max"] <= 1.0 and hz["min"] >= 59
        out.append(f"{group}: {'meets' if ok else 'MISSES'} {hz['median']:.0f} Hz (worst run missed {missed['max']}% of vsyncs)")
    return out


BANNER = {
    "host": "HOST. Rust work in a desktop process: no display, no native views. These are not frame times.",
    "emulator": "ANDROID EMULATOR on a Mac. Not a phone. These say nothing about how fast a phone is.",
    "simulator": "iOS SIMULATOR on a Mac. Not a phone. These say nothing about how fast a phone is.",
    "device": "PHYSICAL DEVICE.",
}
SHOWN = ["interval_ms.p50", "interval_ms.p95", "interval_ms.p99", "missed_pct", "missed_vsyncs", "work_ms.p95", "work_ms.p99",
         "mount_ms.p95", "motion_ms.p95", "window_frame_ms.p95", "hwui.frame_ms.p50", "hwui.frame_ms.p95", "hwui.frame_ms.p99",
         "hwui.gpu_ms.p95", "hwui.janky_pct", "ui_cpu_ms_per_s", "ui_cpu_ms.p50", "ui_cpu_ms.p95", "ui_cpu_ms.p99",
         "ui_waited_ms", "input_to_vsync_ms.p95", "cpu_pct_of_core", "heap_growth_mb", "pss_mb",
         "startup_ms", "thermal_status", "cpu_us.mean", "cpu_us.p95", "wall_us.p95", "cpu_us_when_ops.p50", "cpu_us_when_ops.p95", "encode_us.p95",
         "ops", "wire_bytes", "mount.cpu_us", "mount.nodes", "total_ms"]


def show(report):
    e = report["evidence"]
    dates = [r["at"] for r in report["runs"]]
    print(f"== {BANNER[e]}\n   {report['kind']}, built from {report['source'][:7]}{'+changes' if '+' in report['source'] else ''}, runs from {min(dates)} to {max(dates)}, "
          "median [min..max] over runs")
    if report.get("runs_on_a_busy_machine"):
        print(f"   {report['runs_on_a_busy_machine']} of {len(report['runs'])} runs shared the machine with other work: "
              "read the spread, not the median")
    if report.get("android_runner"):
        print("   runner " + " ".join(f"{k.split('_')[1]}={v[:12]}" for k, v in report["android_runner"].items()))
    if software(report["facts"]):
        print(f"   drawn by the CPU ({report['facts']['renderer'][:60]}...), so there are no GPU numbers")
    for group, metrics in report["metrics"].items():
        print(f"\n{group}")
        for name in SHOWN:
            value = metrics.get(f"{e}.{name}")
            if value:
                print(f"  {e}.{name:28} {value['median']:>10} [{value['min']}..{value['max']}] n={value['runs']}")
        if group in report["unmeasured"]:
            print("  UNMEASURED " + ", ".join(f"{n.split('.', 1)[1]} ({why})" for n, why in report["unmeasured"][group].items()))
    pairs = [g for g in report["metrics"] if ":native" in g and g.replace(":native", ":custom") in report["metrics"]]
    if pairs:
        print(f"\nnative against custom, {e} evidence; a difference only where no run of one overlaps a run of the other")
        for group in pairs:
            native, custom = report["metrics"][group], report["metrics"][group.replace(":native", ":custom")]
            for name in SHOWN:
                a, b = custom.get(f"{e}.{name}"), native.get(f"{e}.{name}")
                if a and b and (a["max"] or b["max"]):
                    print(f"  {group.replace(':native', ''):28} {e}.{name:26} {a['median']:>9} -> {b['median']:>9}  {compare(a, b)}")
    print("\n" + "\n".join(targets(report)))
    for reason in report["refused"]:
        print(f"refused: {reason}")


# ---- Commands ----

def workloads(binary, only):
    out = []
    for line in subprocess.check_output([binary, "list"], text=True).splitlines():
        name, arms, fingers = line.split()
        if not only or name in only:
            out.append((name, ["custom", "native"] if arms.endswith("1") else ["custom"], fingers.endswith("1")))
    unknown = set(only) - {name for name, *_ in out}
    if unknown:
        raise Refused(f"no such workload: {sorted(unknown)}")
    return out


def host_binary():
    before, tree = source(), measured_tree()
    subprocess.run(["cargo", "build", "--release", "--locked", "--bin", "scion-perf"], cwd=HERE / "app", check=True,
                   env=os.environ | {"SCION_PERF_SOURCE": before})
    if measured_tree() != tree:
        raise Refused("the checkout changed during the build: run it again")
    return str(HERE / "app/target/release/scion-perf")


def cases_in_turn(cases, run):
    """One run of every case, forwards and then backwards, so that neither arm is always the warm one."""
    return cases if run % 2 else cases[::-1]


def cmd_host(args):
    binary = host_binary()
    cases = [(w, arm, profile) for w, arms, fingers in workloads(binary, args.only) if not fingers
             for profile in (("android", "ios") if len(arms) > 1 else ("android",)) for arm in arms]
    runs, raw, refused, facts, built_from = [], [], set(), None, None
    for run in range(1, args.runs + 1):
        for w, arm, profile in cases_in_turn(cases, run):
            before, at = wait_for_quiet(args.wait), now()
            got = json.loads(subprocess.check_output([binary, w, arm, profile, str(args.seconds)], text=True))
            if not got["optimized"]:
                raise Refused("a debug build")
            if not got["native"]:
                refused.add(f"{w}:{arm}:{profile}: this host has no such native component, so there is no native arm to measure")
                continue
            facts, built_from = got["facts"], got["source"]
            metrics = host_metrics(got["columns"], got["rows"])
            metrics |= {"mount.cpu_us": got["mount"]["cpu_ns"] / 1000} | {f"mount.{k}": got["mount"][k] for k in ("ops", "nodes")}
            runs.append({"run": run, "workload": w, "arm": arm, "profile": profile, "at": at, "load": before, "metrics": metrics})
            raw.append({"columns": got["columns"], "rows": got["rows"]})
        print(f"run {run}/{args.runs}, load {load()}", file=sys.stderr)
    method = {"clock": "the thread's CPU clock around the Rust work of one step, with wall time beside it", "steps_per_second": 60, "seconds": args.seconds,
              "order": "every case once per round, rounds alternate direction, a fresh process each"}
    show(json.loads(save(args.out, document("frame work", facts, binary, built_from, method, runs, sorted(refused),
                                                       {f"{w}:{arm}" for w, arm, _ in cases}), raw).read_text()))


def cmd_android(args):
    apk_runner(args.apk)
    phone = Android(args.serial, args.agent_device)
    binary = host_binary()
    phone.adb("install", "-r", "-g", args.apk, timeout=180)
    # "System UI isn't responding" would cover the app on a slow machine.
    dialogs = phone.sh("settings", "get", "global", "hide_error_dialogs").strip()
    phone.sh("settings", "put", "global", "hide_error_dialogs", "1")
    atexit.register(lambda: phone.sh("settings", *(("delete", "global", "hide_error_dialogs") if dialogs == "null" else
                                                   ("put", "global", "hide_error_dialogs", dialogs))))
    cases = [(w, arm) for w, arms, _ in workloads(binary, args.only) for arm in arms]
    runs, raw, refused, built_from = [], [], {}, None
    for run in range(1, args.runs + 1):
        for w, arm in cases_in_turn(cases, run):
            # Without a native arm there is nothing to hold the drawn one against.
            if "no such native" in refused.get((w, "native"), ""):
                continue
            before, at = wait_for_quiet(args.wait), now()
            try:
                try:
                    start, rows, done, system = phone.run(w, arm, args.seconds)
                except (Refused, subprocess.TimeoutExpired) as error:
                    if "no such native" in str(error):
                        raise
                    print(f"  again, {w}:{arm} run {run}: {error}", file=sys.stderr)
                    start, rows, done, system = phone.run(w, arm, args.seconds)
                metrics = display_metrics(start["columns"], rows) | ui_metrics(done["ui_cpu_us"], done["ui_waited_ms"], start["seconds"])
            except (Refused, subprocess.TimeoutExpired) as error:
                refused[w, arm] = f"{w}:{arm} run {run}: {error}"
                print(f"  refused {refused[w, arm]}", file=sys.stderr)
                continue
            metrics |= system | startup(done)
            built_from = start["source"]
            runs.append({"run": run, "workload": w, "arm": arm, "at": at, "load": [before, load()], "metrics": metrics})
            raw.append({"columns": start["columns"], "rows": rows, "ui_cpu_us": done["ui_cpu_us"], "ui_waited_ms": done["ui_waited_ms"], "seconds": start["seconds"]})
        print(f"run {run}/{args.runs}, load {load()}", file=sys.stderr)
    lone = {w for w, arm in refused if arm == "native" and "no such native" in refused[w, arm]}
    kept = [i for i, r in enumerate(runs) if r["workload"] not in lone]
    runs, raw = [runs[i] for i in kept], [raw[i] for i in kept]
    for w in lone:
        refused[w, "custom"] = f"{w}:custom: left out, there being no native arm here to compare it with"
    method = {"clock": "Choreographer frame times, real time; the app's own timers follow it",
              "warmup_s": 3, "seconds": args.seconds, "input": "agent-device" if args.agent_device else "adb shell input",
              "order": "every case once per round, rounds alternate direction, a fresh process each"}
    show(json.loads(save(args.out, document("frames", phone.facts, args.apk, built_from, method, runs, sorted(refused.values()),
                                                       {f"{w}:{arm}" for w, arm in cases}), raw).read_text()))
    # A native arm this platform does not have is an answer. Anything else that is short is a failure.
    return finish(incomplete(runs, [f"{w}:{arm}" for w, arm in cases], args.runs, {f"{w}:{arm}" for w in lone for arm in ("custom", "native")}))


def cmd_startup(args):
    apk_runner(args.apk)
    phone = Android(args.serial, None)
    phone.adb("install", "-r", "-g", args.apk, timeout=180)
    phone.sh("cmd", "package", "compile", "-m", "speed", "-f", PACKAGE, timeout=180)
    runs, built_from = [], None
    for run in range(0, args.runs + 1):
        # A cold start ends the process first; a warm one keeps it and makes a new activity.
        for kind, flags in (("cold", ("-S",)), ("warm", ("--activity-clear-task",))):
            before, at = wait_for_quiet(args.wait), now()
            said = phone.start(*flags, "--es", "scion.bench", "perf:list_scroll", "--es", "scion.bench_seconds", "1")
            state, total = re.search(r"LaunchState: (\w+)", said), re.search(r"TotalTime: (\d+)", said)
            time.sleep(4)
            log = phone.adb("logcat", "-d", "-v", "raw", "--pid", phone.sh("pidof", PACKAGE).strip(), "-s", "ScionBench")
            said_source = re.search(r'"source":"([^"]+)"', log)
            built_from = said_source[1] if said_source else built_from
            if not state or not total or state[1].lower() != kind:
                raise Refused(f"asked for a {kind} start and got: {said}")
            if run:  # The first launch after an install does work no later one does.
                runs.append({"run": run, "workload": f"start_{kind}", "arm": "custom", "at": at, "load": before, "metrics": {"total_ms": int(total[1])}})
    phone.sh("am", "force-stop", PACKAGE)
    method = {"clock": "am start -W TotalTime: the launch intent to the first frame of the window",
              "cold": "the process was ended; the page cache was not dropped, which needs root", "warm": "same process, new activity"}
    show(json.loads(save(args.out, document("start-up", phone.facts, args.apk, built_from, method, runs, []), [{} for _ in runs]).read_text()))


def cmd_ios(args):
    """Logs that `run_ios.sh` saved, one for each launch."""
    runs, raw, refused, facts, counts, sources = [], [], [], None, {}, set()
    for path in args.logs:
        try:
            start, rows, done = parse_log(pathlib.Path(path).read_text(errors="replace"))
            check_run(start, rows, done)
        except Refused as error:
            refused.append(f"{path}: {error}")
            continue
        if start["facts"].get("os") != "ios" or (facts and facts["simulator_target"] != start["facts"]["simulator_target"]):
            raise Refused(f"{path} is from another system than the logs before it")
        facts = start["facts"] | {"model": args.model, "system": args.os}
        sources.add(start["source"])
        if len(sources) > 1:
            raise Refused(f"the logs come from two builds: {sources}")
        key = (start["workload"], start["arm"])
        counts[key] = counts.get(key, 0) + 1
        metrics = display_metrics(start["columns"], rows) | ui_metrics(done["ui_cpu_us"], done["ui_waited_ms"], start["seconds"]) | startup(done)
        at = datetime.datetime.fromtimestamp(os.path.getmtime(path), datetime.timezone.utc).isoformat(timespec="seconds")
        runs.append({"run": counts[key], "workload": key[0], "arm": key[1], "at": at, "metrics": metrics})
        raw.append({"columns": start["columns"], "rows": rows, "ui_cpu_us": done["ui_cpu_us"], "ui_waited_ms": done["ui_waited_ms"], "seconds": start["seconds"]})
    if not runs:
        raise Refused(f"no log holds a whole run: {refused}")
    method = {"clock": "CADisplayLink timestamps, real time; the app's own timers follow it", "warmup_s": 3,
              "not_covered": "the render server: record Instruments' Animation Hitches beside it"}
    show(json.loads(save(args.out, document("frames", facts, None, sources.pop(), method, runs, refused), raw).read_text()))
    return finish(refused)


def cmd_source(args):
    print(measured_tree() if args.tree else source())


def cmd_whatis(args):
    print(derive_class(Android(args.serial, None).facts))


def cmd_report(args):
    for path in args.files:
        report = json.loads(pathlib.Path(path).read_text())
        bad = problems(report, pathlib.Path(path).parent)
        if bad:
            raise Refused(f"{path}: {bad}")
        show(report)


def cmd_verify(args):
    failed = False
    for path in args.files:
        bad = problems(json.loads(pathlib.Path(path).read_text()), pathlib.Path(path).parent)
        failed |= bool(bad)
        print(f"{'REFUSED' if bad else 'ok':8} {path}" + "".join(f"\n         {b}" for b in bad))
    return 1 if failed else 0


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(required=True)

    def command(name, run, runs=None, seconds=None):
        sub = commands.add_parser(name)
        sub.set_defaults(run=run)
        if runs:
            sub.add_argument("--out", required=True)
            sub.add_argument("--runs", type=int, default=runs)
            sub.add_argument("--wait", type=float, default=120, help="seconds to wait for a quiet machine before each run")
        if seconds:
            sub.add_argument("--seconds", type=float, default=seconds)
            sub.add_argument("--only", type=lambda s: s.split(","), default=[])
        return sub

    command("host", cmd_host, 7, 6)
    for sub in (command("android", cmd_android, 5, 8), command("startup", cmd_startup, 10)):
        sub.add_argument("--apk", required=True)
        sub.add_argument("--serial")
    commands.choices["android"].add_argument("--agent-device", help="a command that sends touches, in place of adb's")
    ios = command("ios", cmd_ios)
    ios.add_argument("--out", required=True)
    ios.add_argument("--model", required=True)
    ios.add_argument("--os", required=True)
    ios.add_argument("logs", nargs="+")
    command("source", cmd_source).add_argument("--tree", action="store_true", help="a hash that only a change to the app moves")
    command("whatis", cmd_whatis).add_argument("--serial")
    command("report", cmd_report).add_argument("files", nargs="+")
    command("verify", cmd_verify).add_argument("files", nargs="+")
    args = parser.parse_args()
    try:
        return args.run(args) or 0
    except Refused as error:
        print(f"refused: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
