#!/usr/bin/env python3
"""Developer-environment and binary-size benchmark. See README.md for the method and its biases."""

from __future__ import annotations

import argparse
import datetime
import http.server
import json
import os
import shlex
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
import urllib.request
import zlib
from functools import partial
from pathlib import Path

import parsers
from harness import (
    GIB, DiskFloor, EditGuard, HarnessError, Sampler, StubDevice, Workspace, android_env, busy_reasons, environment, free_disk,
    kill_group, output, run_measured, sweep,
)

SCHEMA = 1
REPO = Path(__file__).resolve().parents[2]
SCENARIOS = ("build", "hot-reload", "web", "lock", "size")
TARGETS = {"host": None, "ios": "aarch64-apple-ios", "android": "aarch64-linux-android"}
WASM = "wasm32-unknown-unknown"
MEASUREMENT, VALIDATION = "measurement", "contaminated-validation-only"
APP = "bench-app"
# What each edit touches. `leaf` is a crate directly under the app, with few dependents; `core` is the
# crate almost everything depends on; `app` is the package being built.
EDITS = {
    "app": {
        "leaf": "apps/bench-app/crates/features/home/src/screens/home.rs",
        "core": "framework/crates/scion-core/src/lib.rs",
        "app": "apps/bench-app/src/lib.rs",
    },
    "framework": {
        "leaf": "framework/crates/scion-ui/src/lib.rs",
        "core": "framework/crates/scion-core/src/lib.rs",
        "app": "framework/examples/hello-lippie/src/lib.rs",
    },
}
HOT_FILE, HOT_TEXT = EDITS["app"]["leaf"], '"Increment (+1)"'
WEB_FILE, WEB_TEXT, WEB_PACKAGE = EDITS["framework"]["app"], '"Increment (+1)"', "hello-lippie-wasm"


def cargo_path(choice):
    """`fork` is ~/.cargo/bin/cargo, `upstream` the active rustup toolchain's own cargo."""
    if choice == "upstream":
        root = output(["rustc", "--print", "sysroot"])
        path = Path((root or "").strip()) / "bin" / "cargo"
    elif choice == "fork":
        path = Path.home() / ".cargo" / "bin" / "cargo"
    else:
        path = Path(shutil.which(choice) or choice)
    if not path.is_file():
        raise HarnessError("no cargo at %s" % path)
    return path.resolve()


class Bench:
    def __init__(self, args, ws, out):
        self.a, self.ws, self.out = args, ws, out
        self.seq = self.failed = 0
        self.floor = int(args.disk_floor_gib * GIB)
        self.records = out / "runs.jsonl"

    # -- records ---------------------------------------------------------------------------------

    def emit(self, record):
        with open(self.records, "a") as f:
            f.write(json.dumps(record, sort_keys=True) + "\n")

    def record(self, scenario, project, target, step, rep, status="ok", **data):
        """One line of raw data. A failed or skipped step is a record too, never a silent gap."""
        self.seq += 1
        self.failed += status == "failed"
        foreign = data.get("foreign_build_processes") or []
        contaminated = bool(foreign) or self.a.label == VALIDATION
        rec = dict(data, type="run", seq=self.seq, scenario=scenario, project=project, target=target, step=step, rep=rep,
                   status=status, contaminated=contaminated)
        self.emit(rec)
        shown = " ".join("%s=%s" % (k, round(rec[k], 3)) for k in ("wall_s", "latency_s", "file_bytes") if k in rec)
        print("[%03d] %s %s/%s %s #%d: %s %s" % (self.seq, scenario, project, target, step, rep, status, shown or rec.get("reason", "")), flush=True)
        return rec

    def skip(self, scenario, project, target, reason):
        self.record(scenario, project, target, "-", 0, "skipped", reason=reason)

    def build(self, scenario, project, target, step, rep, directory, args, extra_env=None, prefix=(), measured=True, **data):
        """One cargo build with its storage growth. `measured=False` is a build the harness needs
        but does not report (returning to the baseline); it is still recorded, as `settle`."""
        env = dict(self.ws.env(directory), **(extra_env or {}))
        before = self.ws.usage(directory)
        log = self.ws.logs / ("%04d-%s" % (self.seq, step))
        cmd = list(prefix) + [self.ws.cargo, "build", "--message-format=json"] + list(args)
        if measured and self.a.cooldown:
            time.sleep(self.a.cooldown)
        rec, stdout = run_measured(cmd, directory, env, log, self.ws.root, self.floor)
        after = self.ws.usage(directory)
        units = parsers.parse_cargo_messages(stdout)
        files = {k: units.pop(k) for k in ("files", "executables")}
        rec.update(units, storage_bytes=after, storage_growth_bytes={k: after[k] - before[k] for k in after}, **data)
        status = "ok" if rec["exit"] == 0 else "failed"
        rec = self.record(scenario, project, target, step if measured else "settle", rep, status, **rec)
        if status == "failed":
            raise HarnessError("%s failed: %s" % (step, rec["stderr_tail"][-400:]))
        return rec, files

    # -- projects --------------------------------------------------------------------------------

    def project(self, name):
        if name == "framework":
            self.ws.copy_framework()
            return self.ws.framework
        if not self.a.scion_bin:
            raise HarnessError("needs a scion CLI: pass --scion-bin or set SCION_BIN")
        return self.ws.scaffold(self.a.scion_bin)

    def build_args(self, project, target):
        args = []
        if project == "framework":
            packages = self.a.framework_packages.split(",")
            # The CLI and other host tools do not cross-compile: a mobile target builds the example.
            if packages == ["workspace"] and target == "host":
                args.append("--workspace")
            else:
                for p in ["hello-lippie"] if packages == ["workspace"] else packages:
                    args += ["-p", p]
        if TARGETS[target]:
            args += ["--target", TARGETS[target]]
        return args

    def target_env(self, target):
        if target != "android":
            return {}
        env = android_env()
        if env is None:
            raise HarnessError("no Android NDK under ANDROID_HOME")
        return env

    # -- scenarios -------------------------------------------------------------------------------

    def scenario_build(self):
        for project in self.a.projects:
            for target in self.a.targets:
                self.guarded("build", project, target, partial(self.build_cell, project, target))

    def build_cell(self, project, target):
        directory = self.project(project)
        run = partial(self.build, "build", project, target, directory=directory, args=self.build_args(project, target),
                      extra_env=self.target_env(target))
        for rep in range(1, self.a.reps + 1):
            self.ws.wipe(directory)
            run("clean", rep)
            if self.a.flavour == "huacnlee-fork":
                # What a second project on the same machine sees: shared dependencies survive.
                self.ws.wipe(directory, keep_shared_deps=True)
                run("clean-warm-shared-deps", rep)
            run("noop", rep)
            for edit in self.a.edits:
                with EditGuard(self.ws.root) as guard:
                    guard.append(self.ws.root / EDITS[project][edit],
                                 "#[doc(hidden)] pub const fn scion_bench_probe() -> u64 { %d }" % time.time_ns())
                    rec, _ = run("incremental-" + edit, rep, edited_file=EDITS[project][edit])
                    if not rec["rebuilt_units"]:
                        raise HarnessError("the edit to %s rebuilt nothing" % EDITS[project][edit])
                run("settle", rep, measured=False)
        self.ws.wipe(directory)

    def scenario_hot_reload(self):
        self.guarded("hot-reload", "app", WASM, self.hot_reload)

    def hot_reload(self):
        """Edit on disk -> watcher -> guest rebuilt -> last byte received by the stub device."""
        directory = self.project("app")
        self.ws.wipe(directory)
        if free_disk(self.ws.root) < self.floor:
            raise DiskFloor("free disk is below the floor")
        env = self.ws.env(directory, scion=True)
        stub = StubDevice()
        log = self.ws.logs / "scion-dev.stdout"
        with open(log, "wb") as out, EditGuard(self.ws.root) as guard:
            start = time.perf_counter()
            proc = subprocess.Popen(
                [str(self.a.scion_bin), "dev", "--dir", str(directory), "--package", APP, "--no-install", "--device", "127.0.0.1:%d" % stub.port],
                cwd=str(directory), env=env, stdin=subprocess.DEVNULL, stdout=out, stderr=subprocess.STDOUT,
                start_new_session=True)
            sampler = Sampler(proc.pid, self.ws.root, self.floor)
            sampler.start()
            alive = lambda: proc.poll() is None  # noqa: E731
            try:
                while b"Watching" not in log.read_bytes():
                    if not alive() or time.perf_counter() - start > self.a.timeout:
                        raise HarnessError("scion dev did not start: " + log.read_text(errors="replace")[-600:])
                    time.sleep(0.1)
                self.record("hot-reload", "app", WASM, "session-start", 1, wall_s=time.perf_counter() - start,
                            foreign_build_processes=sorted(sampler.foreign))
                time.sleep(3)  # Let the file watcher deliver events for files it saw being created.
                for rep in range(1, self.a.reps + 1):
                    token = "Probe %d" % time.time_ns()
                    timings = log.read_text(errors="replace").count("Hot reloaded in")
                    guard.replace(self.ws.root / HOT_FILE, HOT_TEXT, '"%s"' % token)
                    edited = time.perf_counter()
                    at, size = stub.wait(token.encode(), self.a.timeout, alive)
                    lines = []
                    for _ in range(50):
                        lines = [l for l in log.read_text(errors="replace").splitlines() if "Hot reloaded in" in l]
                        if len(lines) > timings:
                            break
                        time.sleep(0.05)
                    own = parsers.parse_dev_timing(lines[-1]) if len(lines) > timings else None
                    self.record("hot-reload", "app", WASM, "edit-to-delivered", rep, latency_s=at - edited, module_bytes=size,
                                cli_reported_ms=own, edited_file=HOT_FILE, peak_tree_rss_bytes=sampler.peak_rss,
                                foreign_build_processes=sorted(sampler.foreign),
                                segment="file written -> 120 ms watcher debounce -> guest compiled -> last byte received over loopback; "
                                        "excludes network transfer to a device and applying the module")
            finally:
                kill_group(proc.pid)
                proc.wait()
                sampler.result()
                stub.close()
        self.ws.wipe(directory)

    def scenario_web(self):
        self.guarded("web", "framework", WASM, self.web)

    def web(self):
        """Edit on disk -> `scion web build` -> new app.wasm fetched over loopback HTTP."""
        if not self.a.scion_bin:
            raise HarnessError("needs a scion CLI: pass --scion-bin or set SCION_BIN")
        directory = self.project("framework")
        self.ws.wipe(directory)
        dist = self.ws.root / "dist"
        cmd = [self.a.scion_bin, "web", "build", WEB_PACKAGE, dist, "--release"]
        env = self.ws.env(directory, scion=True)

        def run(name):
            rec, _ = run_measured(cmd, directory, env, self.ws.logs / name, self.ws.root, self.floor)
            if rec["exit"] != 0:
                raise HarnessError("scion web build failed: " + rec["stderr_tail"][-400:])
            return rec

        self.record("web", "framework", WASM, "clean", 1, **run("web-clean"))
        handler = partial(QuietHandler, directory=str(dist))
        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            for rep in range(1, self.a.reps + 1):
                with EditGuard(self.ws.root) as guard:
                    token = "Probe %d" % time.time_ns()
                    guard.replace(self.ws.root / WEB_FILE, WEB_TEXT, '"%s"' % token)
                    edited = time.perf_counter()
                    rec = run("web-%d" % rep)
                    with urllib.request.urlopen("http://127.0.0.1:%d/app.wasm" % server.server_port) as r:
                        body = r.read()
                    latency = time.perf_counter() - edited
                    if token.encode() not in body:
                        raise HarnessError("the served module does not contain the edit")
                    self.record("web", "framework", WASM, "edit-to-served", rep, latency_s=latency, module_bytes=len(body),
                                edited_file=WEB_FILE,
                                segment="file written -> `scion web build --release` -> app.wasm fetched over loopback; excludes noticing "
                                        "the edit (no watcher), the browser reload, wasm compilation and first paint", **rec)
        finally:
            server.shutdown()
            server.server_close()
        self.ws.wipe(directory)

    def scenario_lock(self):
        self.guarded("lock", self.a.projects[0], "host", self.lock)

    def lock(self):
        """The same no-op build run directly and through the lock, in alternating order."""
        if not self.a.lock_cmd:
            return self.skip("lock", self.a.projects[0], "host", "no --lock-cmd given")
        prefix = shlex.split(self.a.lock_cmd)
        if not shutil.which(prefix[0]):
            return self.skip("lock", self.a.projects[0], "host", "lock command not found: %s" % prefix[0])
        project = self.a.projects[0]
        directory = self.project(project)
        args = self.build_args(project, "host")
        # A coordinator may need its own variables; the direct build gets the same ones.
        extra = {k: v for k, v in os.environ.items() if k.startswith("SCION_")}
        self.build("lock", project, "host", "settle", 0, directory, args, extra, measured=False)
        self.build("lock", project, "host", "settle", 0, directory, args, extra, measured=False)
        for rep in range(1, self.a.reps + 1):
            order = [("noop-direct", ()), ("noop-locked", prefix)]
            for step, pre in order if rep % 2 else reversed(order):
                rec, _ = self.build("lock", project, "host", step, rep, directory, args, extra, prefix=pre)
                if rec["rebuilt_units"]:
                    raise HarnessError("%s rebuilt %d units: the lock command changes the build environment, so the pair is not "
                                       "comparable" % (step, rec["rebuilt_units"]))
            rec, _ = run_measured(prefix + ["/usr/bin/true"], directory, dict(self.ws.env(directory), **extra),
                                  self.ws.logs / ("lock-true-%d" % rep), self.ws.root, self.floor)
            self.record("lock", project, "host", "lock-around-true", rep, "ok" if rec["exit"] == 0 else "failed", **rec)
        self.ws.wipe(directory)

    def scenario_size(self):
        for target in ("ios", "android", "wasm"):
            self.guarded("size", "app", TARGETS.get(target) or WASM, partial(self.size, target))

    def size(self, target):
        """Release artifact of the untouched scaffold. One build: size does not vary between runs."""
        directory = self.project("app")
        self.ws.wipe(directory)
        triple = TARGETS.get(target) or WASM
        build_dir, extra = directory, self.target_env(target)
        args = ["--release", "--target", triple]
        if target == "ios":
            args += ["-p", APP, "--bin", APP]
        elif target == "android":
            args += ["-p", APP, "--lib"]
        else:
            build_dir = self.wasm_guest(directory)
            args += ["--lib"]
        _, files = self.build("size", "app", triple, "release-build", 1, build_dir, args, extra)
        suffix = {"ios": "/" + APP, "android": ".so", "wasm": ".wasm"}[target]
        found = [f for f in files["files"] if f.endswith(suffix)]
        if not found:
            raise HarnessError("no %s artifact in cargo's messages" % suffix)
        data = Path(found[-1]).read_bytes()
        kind, sections = parsers.binary_sections(data)
        self.record("size", "app", triple, "artifact", 1, file_bytes=len(data), zlib9_bytes=len(zlib.compress(data, 9)), format=kind,
                    sections=sections, artifact=Path(found[-1]).name)
        self.ws.wipe(build_dir)

    def wasm_guest(self, app):
        """`scion new` apps do not export a guest themselves: `scion dev` generates a wrapper crate.
        This is that wrapper with the app's own release profile."""
        guest = self.ws.root / "wasm-guest"
        guest.mkdir(exist_ok=True)
        profile = (app / "Cargo.toml").read_text().split("[profile.release]", 1)
        if len(profile) != 2:
            raise HarnessError("the scaffold has no [profile.release]")
        (guest / "Cargo.toml").write_text(
            '[package]\nname = "%s-guest"\nversion = "0.0.0"\nedition = "2024"\n\n[lib]\ncrate-type = ["cdylib"]\npath = "lib.rs"\n\n'
            '[dependencies]\napp = { package = "%s", path = %s }\nscion-wasm-abi = { path = %s, features = ["guest-exports"] }\n\n'
            "[workspace]\n\n[profile.release]%s"
            % (APP, APP, json.dumps(str(app)), json.dumps(str(self.ws.framework / "crates/scion-wasm-abi")), profile[1].split("\n[")[0]))
        (guest / "lib.rs").write_text("//! Release guest wrapper.\nscion_wasm_abi::export_guest_app!(app::build_app);\n")
        shutil.copyfile(str(self.ws.framework / "Cargo.lock"), str(guest / "Cargo.lock"))
        return guest

    # -- session ---------------------------------------------------------------------------------

    def guarded(self, scenario, project, target, body):
        """A scenario that cannot run is recorded and the session goes on; a full disk ends it."""
        try:
            body()
        except DiskFloor:
            raise
        except (HarnessError, OSError, parsers.ParseError) as e:
            self.record(scenario, project, target, "-", 0, "failed", reason=str(e))

    def run(self):
        for name in self.a.scenarios:
            getattr(self, "scenario_" + name.replace("-", "_"))()


class QuietHandler(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *args):
        pass


def csv(allowed):
    def parse(text):
        items = [x for x in text.split(",") if x]
        bad = [x for x in items if x not in allowed]
        if bad or not items:
            raise argparse.ArgumentTypeError("expected any of %s" % ", ".join(allowed))
        return items
    return parse


def parser():
    p = argparse.ArgumentParser(description=__doc__)
    sub = p.add_subparsers(dest="command", required=True)
    r = sub.add_parser("run", help="measure")
    r.add_argument("--quick", action="store_true", help="one repetition of the smallest scenario; always labelled " + VALIDATION)
    r.add_argument("--scenarios", type=csv(SCENARIOS))
    r.add_argument("--projects", type=csv(("app", "framework")))
    r.add_argument("--targets", type=csv(tuple(TARGETS)))
    r.add_argument("--edits", type=csv(("leaf", "core", "app")))
    r.add_argument("--reps", type=int)
    r.add_argument("--cargo", default="cargo", help="`fork`, `upstream`, a name on PATH or a path (default: cargo)")
    r.add_argument("--scion-bin", default=os.environ.get("SCION_BIN") or shutil.which("scion"), help="scion CLI (default: $SCION_BIN, PATH)")
    r.add_argument("--lock-cmd", default=os.environ.get("SCION_BENCH_LOCK_CMD"), help="command prefix that runs a build under the build lock")
    r.add_argument("--framework-packages", help="`workspace` or a comma-separated list")
    r.add_argument("--out", type=Path, help="result directory (default: under the system temp directory)")
    r.add_argument("--allow-contaminated", action="store_true", help="run on a busy machine; labels the session " + VALIDATION)
    r.add_argument("--max-load", type=float, default=0.3, help="1-minute load per CPU above which to refuse (default 0.3)")
    r.add_argument("--cooldown", type=float, help="seconds to idle before each measured build")
    r.add_argument("--disk-floor-gib", type=float, default=10)
    r.add_argument("--timeout", type=float, default=1800, help="seconds to wait for one hot-reload step")
    r.add_argument("--keep-work", action="store_true", help="keep the temporary workspace for inspection")
    sub.add_parser("sweep", help="delete work directories left by a killed run")
    return p


def resolve(args):
    """Fills the defaults that depend on `--quick`."""
    quick = args.quick
    args.scenarios = args.scenarios or (["build"] if quick else list(SCENARIOS))
    args.projects = args.projects or (["app"] if quick else ["app", "framework"])
    args.targets = args.targets or (["host"] if quick else ["host", "ios"])
    args.edits = args.edits or ["leaf", "core", "app"]
    args.framework_packages = args.framework_packages or ("hello-lippie" if quick else "workspace")
    args.reps = 1 if quick else (args.reps or 5)
    args.cooldown = args.cooldown if args.cooldown is not None else (0 if quick else 5)
    args.label = VALIDATION if quick or args.allow_contaminated else MEASUREMENT
    if args.scion_bin:
        args.scion_bin = Path(args.scion_bin).resolve()
        if not args.scion_bin.is_file():
            raise HarnessError("no scion CLI at %s" % args.scion_bin)
    return args


def interrupted(signum, _frame):
    raise KeyboardInterrupt("signal %d" % signum)


def main(argv=None):
    args = parser().parse_args(argv)
    if args.command == "sweep":
        print("\n".join(sweep()) or "nothing to sweep")
        return 0
    for sig in (signal.SIGTERM, signal.SIGHUP):
        signal.signal(sig, interrupted)
    ws = None
    try:
        args = resolve(args)
        busy = busy_reasons(args.max_load)
        if busy and not args.allow_contaminated:
            print("refusing to measure: %s\n(--allow-contaminated runs anyway and labels the session %s)" % ("; ".join(busy), VALIDATION),
                  file=sys.stderr)
            return 3
        stamp = datetime.datetime.now().strftime("%Y%m%d-%H%M%S")
        out = args.out or Path(tempfile.gettempdir()) / "scion-devenv-results" / stamp
        if (out / "runs.jsonl").exists():
            raise HarnessError("%s already has results" % out)
        out.mkdir(parents=True, exist_ok=True)
        ws = Workspace(REPO, cargo_path(args.cargo), keep=args.keep_work)
        env = environment(ws.cargo, ws.env(), ws.root)
        env["cargo"]["path"] = str(ws.cargo.resolve())
        args.flavour = env["cargo"]["flavour"]
        bench = Bench(args, ws, out)
        bench.emit({
            "type": "session", "schema": SCHEMA, "label": args.label, "started": datetime.datetime.now().astimezone().isoformat(),
            "busy_reasons": busy, "environment": env, "removed_environment": sorted(ws.stripped),
            "source": {"head": (output(["git", "rev-parse", "HEAD"], cwd=str(REPO)) or "").strip(),
                       "dirty": bool(output(["git", "status", "--porcelain"], cwd=str(REPO)))},
            "scion_bin": {"path": str(args.scion_bin), "sha256": sha256(args.scion_bin)} if args.scion_bin else None,
            "options": {k: v for k, v in vars(args).items() if isinstance(v, (str, int, float, bool, list, type(None)))},
        })
        print("label: %s\nresults: %s" % (args.label, bench.records), flush=True)
        bench.run()
        bench.emit({"type": "end", "completed": True, "runs": bench.seq, "failed": bench.failed})
        if bench.failed:
            print("%d step(s) failed; the summary lists them" % bench.failed, file=sys.stderr)
        return 1 if bench.failed else 0
    except KeyboardInterrupt as e:
        print("interrupted (%s): files restored, results so far are kept" % (str(e) or "Ctrl-C"), file=sys.stderr)
        return 130
    except HarnessError as e:
        print("error: %s" % e, file=sys.stderr)
        return 1
    finally:
        if ws:
            ws.close()


def sha256(path):
    import hashlib
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


if __name__ == "__main__":
    sys.exit(main())
