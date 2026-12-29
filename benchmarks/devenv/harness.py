"""Processes, isolation, sampling and restoration for the dev-environment benchmark."""

from __future__ import annotations

import base64
import hashlib
import os
import platform
import shutil
import signal
import socket
import struct
import subprocess
import tempfile
import threading
import time
from pathlib import Path

import parsers

GIB = 1 << 30
MARKER = ".scion-devenv-work"
WORK_PREFIX = "scion-devenv-"
# Settings that would silently change what is compiled. Removed for every run and listed in the
# session record. CARGO_BUILD_JOBS is kept (and recorded): a coordinator may cap it on purpose.
STRIPPED_ENV = ("RUSTFLAGS", "RUSTC", "RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER", "SDKROOT", "MACOSX_DEPLOYMENT_TARGET")
STRIPPED_PREFIXES = ("CARGO_", "SCION_")
KEPT_ENV = ("CARGO_BUILD_JOBS",)


class HarnessError(RuntimeError):
    """A scenario that could not be measured."""


class DiskFloor(HarnessError):
    """Free disk fell below the floor."""


def output(cmd, env=None, cwd=None):
    """stdout of `cmd`, or None when it is missing or fails."""
    try:
        r = subprocess.run(cmd, env=env, cwd=cwd, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, timeout=60)
    except (OSError, subprocess.TimeoutExpired):
        return None
    return r.stdout.decode("utf-8", "replace") if r.returncode == 0 else None


def ps_rows():
    return parsers.parse_ps(output(["ps", "-axo", "pid=,ppid=,pgid=,rss=,comm="]) or "")


def free_disk(path):
    return shutil.disk_usage(str(path)).free


def power_state():
    """Thermal and power state, as text, where the OS lets an unprivileged process read it."""
    if platform.system() != "Darwin":
        return {"thermal": None, "power_source": None, "low_power_mode": None}
    therm = output(["pmset", "-g", "therm"])
    batt = output(["pmset", "-g", "batt"])
    low = [l.split()[-1] for l in (output(["pmset", "-g"]) or "").splitlines() if "lowpowermode" in l]
    return {
        "thermal": " | ".join(l.strip() for l in therm.splitlines() if l.strip()) if therm else None,
        "power_source": batt.splitlines()[0].strip() if batt else None,
        "low_power_mode": low[0] if low else None,
    }


def memory_state():
    if platform.system() == "Darwin":
        total = output(["sysctl", "-n", "hw.memsize"])
        return {
            "total_bytes": int(total) if total else None,
            "swap": (output(["sysctl", "-n", "vm.swapusage"]) or "").strip() or None,
            "vm_stat": (output(["vm_stat"]) or "").strip() or None,
        }
    try:
        info = Path("/proc/meminfo").read_text()
    except OSError:
        return {"total_bytes": None}
    kib = {l.split(":")[0]: int(l.split()[1]) for l in info.splitlines() if len(l.split()) > 1}
    return {
        "total_bytes": kib.get("MemTotal", 0) * 1024,
        "available_bytes": kib.get("MemAvailable", 0) * 1024,
        "swap": "free %s of %s KiB" % (kib.get("SwapFree"), kib.get("SwapTotal")),
    }


def toolchain_of(cargo):
    """The rustup toolchain a cargo binary belongs to, or None."""
    parts = Path(cargo).parts
    return parts[-3] if len(parts) > 3 and parts[-4] == "toolchains" and parts[-2] == "bin" else None


def environment(cargo, env, work):
    host = output(["sysctl", "-n", "machdep.cpu.brand_string"]) if platform.system() == "Darwin" else None
    version = output([str(cargo), "-Vv"], env=env)
    if version is None:
        raise HarnessError("cannot run %s" % cargo)
    return {
        "cargo": dict(parsers.parse_cargo_version(version), path=str(cargo)),
        "rustc": (output(["rustc", "-vV"], env=env) or "").strip(),
        "host": {
            "os": platform.platform(),
            "machine": platform.machine(),
            "cpu": (host or platform.processor()).strip(),
            "cpus": os.cpu_count(),
        },
        "load_average": list(os.getloadavg()),
        "free_disk_bytes": free_disk(work),
        "memory": memory_state(),
        "power": power_state(),
        "jobs": env.get("CARGO_BUILD_JOBS", "cargo default"),
    }


def busy_reasons(max_load_per_cpu):
    """Why this machine is not quiet enough to measure on; empty when it is."""
    reasons = []
    load = os.getloadavg()[0] / (os.cpu_count() or 1)
    if load > max_load_per_cpu:
        reasons.append("1-minute load is %.2f per CPU (limit %.2f)" % (load, max_load_per_cpu))
    others = parsers.foreign_builds(ps_rows(), set())
    if others:
        reasons.append("other build processes are running: " + ", ".join(others))
    return reasons


def disk_usage(paths):
    """Allocated bytes under each of `paths`, counting a hard-linked file once."""
    seen, out = set(), {}
    for name, root in paths.items():
        total = 0
        for base, _, files in os.walk(str(root)):
            for f in files:
                try:
                    st = os.lstat(os.path.join(base, f))
                except OSError:
                    continue
                if (st.st_dev, st.st_ino) not in seen:
                    seen.add((st.st_dev, st.st_ino))
                    total += st.st_blocks * 512
        out[name] = total
    out["total"] = sum(out.values())
    return out


class Sampler(threading.Thread):
    """Polls the process table while a command runs.

    `peak_tree_rss` sums resident sizes over the command's whole tree, so pages shared between
    processes are counted once per process and a peak shorter than the interval can be missed.
    """

    def __init__(self, root, work, floor, interval=0.2):
        super().__init__(daemon=True)
        self.root, self.work, self.floor, self.interval = root, work, floor, interval
        self.peak_rss = self.peak_processes = self.samples = 0
        self.foreign = set()
        self.hit_floor = False
        self.stop = threading.Event()

    def run(self):
        while not self.stop.is_set():
            rows = ps_rows()
            tree = parsers.process_tree(rows, self.root)
            live = [r for r in rows if r[0] in tree]
            self.peak_rss = max(self.peak_rss, sum(r[3] for r in live))
            self.peak_processes = max(self.peak_processes, len(live))
            self.foreign.update(parsers.foreign_builds(rows, tree))
            self.samples += 1
            if free_disk(self.work) < self.floor:
                self.hit_floor = True
                kill_group(self.root)
                return
            self.stop.wait(self.interval)

    def result(self):
        self.stop.set()
        self.join()
        return {
            "peak_tree_rss_bytes": self.peak_rss,
            "peak_processes": self.peak_processes,
            "memory_samples": self.samples,
            "foreign_build_processes": sorted(self.foreign),
        }


def kill_group(pid):
    for sig in (signal.SIGTERM, signal.SIGKILL):
        try:
            os.killpg(pid, sig)
        except (ProcessLookupError, PermissionError):
            return
        time.sleep(0.3)


def run_measured(cmd, cwd, env, log, work, floor):
    """Runs `cmd` in its own session and measures it. stdout and stderr go to files, so reading
    cargo's messages never slows cargo down."""
    if free_disk(work) < floor:
        raise DiskFloor("free disk is below the %.0f GiB floor" % (floor / GIB))
    out_path, err_path = Path(str(log) + ".stdout"), Path(str(log) + ".stderr")
    load = list(os.getloadavg())
    with open(out_path, "wb") as out, open(err_path, "wb") as err:
        start = time.perf_counter()
        proc = subprocess.Popen(
            [str(c) for c in cmd], cwd=str(cwd), env=env, stdin=subprocess.DEVNULL, stdout=out, stderr=err, start_new_session=True
        )
        sampler = Sampler(proc.pid, work, floor)
        sampler.start()
        try:
            _, status, usage = os.wait4(proc.pid, 0)
            wall = time.perf_counter() - start
            proc.returncode = os.WEXITSTATUS(status) if os.WIFEXITED(status) else -os.WTERMSIG(status)
        except BaseException:
            kill_group(proc.pid)
            raise
        finally:
            memory = sampler.result()
    if sampler.hit_floor:
        raise DiskFloor("stopped: free disk fell below the %.0f GiB floor" % (floor / GIB))
    unit = 1 if platform.system() == "Darwin" else 1024
    record = {
        "command": [str(c) for c in cmd],
        "exit": proc.returncode,
        "wall_s": wall,
        "cpu_user_s": usage.ru_utime,
        "cpu_system_s": usage.ru_stime,
        "largest_process_rss_bytes": usage.ru_maxrss * unit,
        "load_average_before": load,
        "power": power_state(),
    }
    record.update(memory)
    # A command shorter than the sampling interval is seen once or not at all; the kernel's figure
    # for its largest process is then the better lower bound.
    record["peak_tree_rss_bytes"] = max(memory["peak_tree_rss_bytes"], record["largest_process_rss_bytes"])
    if proc.returncode != 0:
        record["stderr_tail"] = err_path.read_text(errors="replace")[-2000:]
    return record, out_path.read_text(errors="replace")


class EditGuard:
    """Edits files and puts every one back, also when the run is interrupted.

    The harness only ever edits copies inside its own work directory; this keeps those copies
    equal to the source between runs. A restored file gets a *new* mtime on purpose: putting the
    old one back would make cargo treat the artifact of the edited source as fresh.
    """

    def __init__(self, work):
        self.work = Path(work).resolve()
        self.saved = {}

    def _open(self, path):
        path = Path(path).resolve()
        if self.work not in path.parents:
            raise HarnessError("refusing to edit %s: outside the work directory" % path)
        self.saved.setdefault(path, path.read_bytes())
        return path

    def append(self, path, line):
        path = self._open(path)
        path.write_bytes(self.saved[path].rstrip(b"\n") + b"\n" + line.encode() + b"\n")

    def replace(self, path, old, new):
        path = self._open(path)
        if self.saved[path].count(old.encode()) < 1:
            raise HarnessError("%r is not in %s" % (old, path))
        path.write_bytes(self.saved[path].replace(old.encode(), new.encode(), 1))

    def restore(self):
        for path, original in list(self.saved.items()):
            path.write_bytes(original)
            del self.saved[path]

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.restore()


class Workspace:
    """A temporary world: sources, `CARGO_HOME`, target directories and `HOME`.

    `CARGO_TARGET_DIR` does not isolate the huacnlee fork: it ignores the variable, writes final
    artifacts to `<project>/target` and everything else, including dependencies shared by all
    projects, to `$CARGO_HOME/targets`. So isolation means a private `CARGO_HOME` whose `registry`
    and `git` are symlinks to the user's (sources only, nothing to download), plus source copies
    whose `target` directories are ours to delete.
    """

    def __init__(self, repo, cargo, keep=False):
        self.repo, self.keep = Path(repo), keep
        self.root = Path(tempfile.mkdtemp(prefix=WORK_PREFIX)).resolve()
        (self.root / MARKER).write_text("%d\n" % os.getpid())
        self.cargo_home = self.root / "cargo-home"
        self.home = self.root / "home"
        self.logs = self.root / "logs"
        self.bin = self.root / "bin"
        for d in (self.cargo_home, self.home, self.logs, self.bin):
            d.mkdir()
        self.framework = self.root / "framework"
        self.apps = self.root / "apps"
        self.real_cargo_home = Path(os.environ.get("CARGO_HOME") or Path.home() / ".cargo")
        for name in ("registry", "git"):
            if (self.real_cargo_home / name).is_dir():
                (self.cargo_home / name).symlink_to(self.real_cargo_home / name)
        # The registry is the user's: never let a fresh CARGO_HOME decide its files are old.
        (self.cargo_home / "config.toml").write_text('[cache]\nauto-clean-frequency = "never"\n')
        # `scion` runs whatever `cargo` is first on PATH.
        (self.bin / "cargo").symlink_to(Path(cargo).resolve())
        self.cargo = self.bin / "cargo"
        self.toolchain = toolchain_of(Path(cargo).resolve())
        self.stripped = {}

    def env(self, project_dir=None, scion=False):
        env = dict(os.environ)
        for key in list(env):
            if key in STRIPPED_ENV or (key.startswith(STRIPPED_PREFIXES) and key not in KEPT_ENV):
                self.stripped[key] = env.pop(key)
        env["PATH"] = "%s%s%s" % (self.bin, os.pathsep, env.get("PATH", ""))
        env["RUSTUP_HOME"] = os.environ.get("RUSTUP_HOME") or str(Path.home() / ".rustup")
        # A toolchain's own cargo, started without rustup's shim, still finds the shim as `rustc`. Unless the
        # toolchain is named, the shim obeys a dependency's rust-toolchain.toml (simd_cesu8 asks for nightly).
        if self.toolchain:
            env["RUSTUP_TOOLCHAIN"] = self.toolchain
        env["CARGO_HOME"] = str(self.cargo_home)
        env["CARGO_NET_OFFLINE"] = "true"
        env["CARGO_TERM_COLOR"] = "never"
        if project_dir:
            env["CARGO_TARGET_DIR"] = str(self.target_dir(project_dir))
        if scion:
            env["HOME"] = str(self.home)
        return env

    def target_dir(self, project_dir):
        return self.root / "targets" / Path(project_dir).name

    def artifact_roots(self, project_dir):
        """Every place a build of `project_dir` can write, for either cargo."""
        return {
            "cargo_home_shared_deps": self.cargo_home / "targets" / "shared-deps",
            "cargo_home_other": self.cargo_home / "targets",
            "cargo_home_build": self.cargo_home / "build",
            "project_target": Path(project_dir) / "target",
            "configured_target_dir": self.target_dir(project_dir),
        }

    def usage(self, project_dir):
        return disk_usage(self.artifact_roots(project_dir))

    def wipe(self, project_dir, keep_shared_deps=False):
        """Deletes build output so the next build is clean."""
        for name, path in self.artifact_roots(project_dir).items():
            if keep_shared_deps and name == "cargo_home_shared_deps":
                continue
            if keep_shared_deps and name == "cargo_home_other":
                for child in path.iterdir() if path.is_dir() else ():
                    if child.name != "shared-deps":
                        self._delete(child)
                continue
            self._delete(path)

    def _delete(self, path):
        path = Path(path)
        if self.root not in path.resolve().parents:
            raise HarnessError("refusing to delete %s: outside the work directory" % path)
        if path.is_symlink() or path.is_file():
            path.unlink()
        elif path.is_dir():
            shutil.rmtree(str(path))

    def copy_framework(self):
        """Copies the tracked files of the repository as they are on disk."""
        if self.framework.exists():
            return
        listing = output(["git", "ls-files", "-z"], cwd=str(self.repo))
        if not listing:
            raise HarnessError("%s is not a git checkout" % self.repo)
        for name in listing.split("\0"):
            src = self.repo / name
            if not name or name.startswith(("website/", "benchmarks/")) or not src.is_file():
                continue
            dst = self.framework / name
            dst.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(str(src), str(dst))

    def scaffold(self, scion, name="bench-app"):
        """`scion new` against the framework copy, on the framework's lockfile so both projects
        resolve the same dependency versions without the network."""
        app = self.apps / name
        if app.exists():
            return app
        self.copy_framework()
        self.apps.mkdir(exist_ok=True)
        r = subprocess.run(
            [str(scion), "new", name, "--dir", str(self.apps), "--scion-path", str(self.framework)],
            env=self.env(scion=True), stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
        )
        if r.returncode != 0:
            raise HarnessError("scion new failed: " + r.stdout.decode("utf-8", "replace")[-800:])
        shutil.copyfile(str(self.framework / "Cargo.lock"), str(app / "Cargo.lock"))
        return app

    def close(self):
        if not self.keep:
            shutil.rmtree(str(self.root), ignore_errors=True)


def sweep():
    """Deletes work directories whose harness died without cleaning up (SIGKILL, power loss)."""
    removed = []
    for path in Path(tempfile.gettempdir()).resolve().glob(WORK_PREFIX + "*"):
        marker = path / MARKER
        try:
            pid = int(marker.read_text())
        except (OSError, ValueError):
            continue
        try:
            os.kill(pid, 0)
        except ProcessLookupError:
            shutil.rmtree(str(path), ignore_errors=True)
            removed.append(str(path))
        except PermissionError:
            pass
    return removed


def android_env(api=24):
    """Cross-compile variables for arm64 Android, or None without an NDK."""
    sdk = os.environ.get("ANDROID_HOME") or os.environ.get("ANDROID_SDK_ROOT") or str(Path.home() / "Library/Android/sdk")
    found = sorted(Path(sdk).glob("ndk/*/toolchains/llvm/prebuilt/*/bin/aarch64-linux-android%d-clang" % api))
    if not found:
        return None
    clang = found[-1]
    return {
        "CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER": str(clang),
        "CC_aarch64_linux_android": str(clang),
        "AR_aarch64_linux_android": str(clang.with_name("llvm-ar")),
        # What `scion ship` passes: 16 KiB pages change the padding, so they change the size.
        "RUSTFLAGS": "-C link-arg=-Wl,-z,max-page-size=16384",
    }


class StubDevice:
    """Stands in for a debug app's DevTools server on loopback.

    It speaks enough WebSocket for `scion dev`: handshake, `hello`, receive one binary module,
    answer `hot_result`. It never runs the module, so *apply* time does not exist here.
    """

    def __init__(self):
        self.server = socket.create_server(("127.0.0.1", 0))
        self.port = self.server.getsockname()[1]
        self.messages = []  # (time of last byte, kind, wasm)
        self.cond = threading.Condition()
        self.error = None
        threading.Thread(target=self._accept, daemon=True).start()

    def _accept(self):
        while True:
            try:
                conn, _ = self.server.accept()
            except OSError:
                return
            try:
                with conn:
                    self._serve(conn)
            except (OSError, ValueError, struct.error) as e:
                self.error = repr(e)

    @staticmethod
    def _read(conn, n):
        buf = bytearray()
        while len(buf) < n:
            chunk = conn.recv(min(1 << 20, n - len(buf)))
            if not chunk:
                raise OSError("closed")
            buf += chunk
        return bytes(buf)

    @staticmethod
    def text_frame(text):
        data = text.encode()
        head = b"\x81" + (bytes([len(data)]) if len(data) < 126 else b"\x7e" + struct.pack(">H", len(data)))
        return head + data

    def _serve(self, conn):
        request = b""
        while b"\r\n\r\n" not in request:
            request += self._read(conn, 1)
        key = [l.split(b":", 1)[1].strip() for l in request.split(b"\r\n") if l.lower().startswith(b"sec-websocket-key")][0]
        accept = base64.b64encode(hashlib.sha1(key + b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11").digest())
        conn.sendall(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: " + accept + b"\r\n\r\n")
        conn.sendall(self.text_frame('{"type":"hello","protocol":1,"os":"stub","pid":0,"hot_reload":true,"hot_protocol":1}'))
        while True:
            op, size = self._read(conn, 2)
            masked, size = size & 0x80, size & 0x7F
            if size == 126:
                size = struct.unpack(">H", self._read(conn, 2))[0]
            elif size == 127:
                size = struct.unpack(">Q", self._read(conn, 8))[0]
            mask = self._read(conn, 4) if masked else b"\0\0\0\0"
            body = self._read(conn, size)
            at = time.perf_counter()
            if op & 0xF == 8:
                return
            if op & 0xF != 2:
                continue
            key = (mask * (size // 4 + 1))[:size]
            body = (int.from_bytes(body, "big") ^ int.from_bytes(key, "big")).to_bytes(size, "big") if size else b""
            kind, build_id, wasm = parsers.parse_hot_message(body)
            conn.sendall(self.text_frame('{"type":"hot_result","build_id":%d,"ok":true,"apply_us":0,"preserved":0}' % build_id))
            with self.cond:
                self.messages.append((at, kind, wasm))
                self.cond.notify_all()

    def wait(self, token, timeout, alive):
        """The first module containing `token`: (time of its last byte, size)."""
        deadline = time.monotonic() + timeout
        with self.cond:
            while True:
                for at, kind, wasm in self.messages:
                    if kind == 4:
                        raise HarnessError("scion dev reported a build error")
                    if wasm and token in wasm:
                        self.messages.clear()
                        return at, len(wasm)
                if time.monotonic() > deadline or not alive():
                    raise HarnessError("no rebuilt module arrived (stub error: %s)" % self.error)
                self.cond.wait(0.5)

    def close(self):
        self.server.close()
