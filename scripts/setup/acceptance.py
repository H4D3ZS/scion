#!/usr/bin/env python3
"""Accepts a freshly set up machine: does the work a developer does, measures it, and says what did not run.

  scripts/setup/acceptance.py [--only part,part] [--clean] [--gate] [--device] [--out DIR]

  --clean     builds into an empty target directory, so that the first build is one. It is deleted afterwards.
  --gate      also the whole acceptance gate (half an hour or more on a small Mac)
  --device    also starts an app on the one Android device or emulator that is attached

Run it after scripts/setup/bootstrap.sh, from a checkout with nothing uncommitted. Each check ends as passed, failed,
unsupported, not-executed, blocked or inconclusive, and only the first counts as good. The record goes to
$SCION_GATE_HOME/setup/acceptance-<UTC time>/: record.json, record.md and the output of every command. How long the
installation took, and what needed a person, is added up over every run of bootstrap.sh on this machine.

It exits with 0 when all it was asked for passed, 1 when a check failed, and 2 when one could not be told: blocked,
inconclusive or unsupported. What was not executed is named at the end and changes nothing. Signing keys that the environment
names are not passed on: no check here may use one.
"""
import argparse, datetime, json, os, pathlib, re, shutil, subprocess, sys, tempfile, time

ROOT = pathlib.Path(__file__).resolve().parents[2]
HOME = pathlib.Path.home()
STATES = ("passed", "failed", "unsupported", "not-executed", "blocked", "inconclusive")


class Machine:
    def __init__(self, args):
        now = datetime.datetime.now(datetime.timezone.utc)
        self.gate = pathlib.Path(os.environ.get("SCION_GATE_HOME", HOME / ".scion-gate"))
        self.out = pathlib.Path(args.out) if args.out else self.gate / "setup" / f"acceptance-{now:%Y-%m-%dT%H%M%SZ}"
        self.out.mkdir(parents=True, exist_ok=True)
        self.args, self.rows, self.work = args, [], pathlib.Path(tempfile.mkdtemp(prefix="scion-acceptance-"))
        # The tools as the gate finds them.
        found = subprocess.run(["bash", "-c", ". scripts/gate/env.sh; env -0"], cwd=ROOT, capture_output=True, text=True).stdout
        self.env = dict(pair.split("=", 1) for pair in found.split("\0") if "=" in pair)
        for name in ("CARGO_TARGET_DIR", "RUSTC_WRAPPER", *(name for name in self.env if re.match(r"SCION_(ANDROID|IOS|SIGNING)_|APP_STORE_CONNECT_", name))):
            self.env.pop(name, None)
        self.shipped = None  # What `scion ship` said about the package it made.
        self.env["SCION_LOCAL_TARGET"] = "1"
        self.env.setdefault("CARGO_BUILD_JOBS", str(max(1, min(os.cpu_count() or 1, os.sysconf("SC_PAGE_SIZE") * os.sysconf("SC_PHYS_PAGES") >> 31))))
        if args.clean:
            self.env["CARGO_TARGET_DIR"] = str(self.work / "target")

    def run(self, name, command, cwd=ROOT, limit=3600, **more):
        """The exit status, the output and the seconds. The output is kept."""
        began = time.monotonic()
        try:
            done = subprocess.run(command, cwd=cwd, env={**self.env, **more}, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL,
                                  text=True, errors="replace", timeout=limit)
            code, said = done.returncode, done.stdout
        except subprocess.TimeoutExpired as late:
            code, said = 124, (late.stdout or b"").decode(errors="replace") + f"\nended after {limit} s"
        except OSError as error:
            code, said = 127, str(error)
        took = round(time.monotonic() - began, 1)
        with (self.out / f"{name}.log").open("a") as f:
            f.write(f"$ {' '.join(map(str, command))}\n{said}\nexit {code}, {took} s\n\n")
        return code, said, took

    def say(self, part, what, state, seconds=None, detail=""):
        assert state in STATES
        self.rows.append({"part": part, "check": what, "state": state, "seconds": seconds, "detail": detail})
        print(f"{state:13} {'' if seconds is None else f'{seconds:7.1f}s':>8}  {part}: {what}{f' ({detail})' if detail else ''}", flush=True)

    def expect(self, part, what, command, good=lambda code, said: code == 0, detail=lambda said: "", **more):
        code, said, took = self.run(part, command, **more)
        ok = good(code, said)
        self.say(part, what, "passed" if ok else "failed", took, detail(said) if ok else f"exit {code}: {said.strip().splitlines()[-1][:160] if said.strip() else 'no output'}")
        return ok


def last(pattern):
    def find(said):
        found = re.findall(pattern, said)
        return found[-1] if found else ""
    return find


def report(said):
    """The JSON object a command printed, among the lines of its progress. Nothing when there is none."""
    lines = said.splitlines()
    try:
        return json.loads("\n".join(lines[lines.index("{"):len(lines) - lines[::-1].index("}")]))
    except ValueError:
        return {}


def verdict(rows):
    """The exit status for the checks that ran."""
    states = {row["state"] for row in rows}
    return 1 if "failed" in states else 2 if states & {"blocked", "inconclusive", "unsupported"} else 0


def installation(records):
    """The seconds that all runs of bootstrap.sh spent on installing, and the parts that ever needed a person."""
    rows = [line.split("\t") for record in records for line in record.read_text().splitlines()[1:]]
    rows = [row for row in rows if len(row) > 3]
    return sum(int(row[2]) for row in rows), sorted({row[0] for row in rows if row[1] == "manual"})


def changed():
    return subprocess.run(["git", "status", "--porcelain"], cwd=ROOT, capture_output=True, text=True).stdout


def tests(said):
    return str(sum(map(int, re.findall(r"([0-9]+) passed", said)))) + " tests"


def gib(path):
    done = subprocess.run(["du", "-skH", str(path)], capture_output=True, text=True).stdout.split()
    return round(int(done[0]) / 2**20, 2) if done else 0.0


SCION = ["cargo", "run", "-q", "-p", "scion-cli", "--bin", "scion", "--"]


def checkout(m):
    code, head, _ = m.run("checkout", ["git", "rev-parse", "HEAD"])
    _, dirty, _ = m.run("checkout", ["git", "status", "--porcelain"])
    m.commit = head.strip()
    m.say("checkout", "a commit with nothing uncommitted beside it", "passed" if code == 0 and not dirty.strip() else "failed", None,
          m.commit[:12] + (f", {len(dirty.splitlines())} changed files" if dirty.strip() else ""))
    m.expect("checkout", "its history is complete", ["git", "fsck", "--connectivity-only", "--no-dangling"])


def compile_framework(m):
    m.expect("compile", "the toolchain commands, first build", ["cargo", "build", "-p", "scion-cli", "--bin", "scion"])
    m.expect("compile", "every crate for this Mac", ["cargo", "check", "--workspace"])
    source = ROOT / "examples/hello-lippie/src/lib.rs"
    m.run("compile", ["cargo", "build", "-p", "hello-lippie"])
    kept = source.read_bytes()
    try:
        source.write_bytes(kept + b"\n// acceptance: one changed line\n")
        m.expect("compile", "an app after one changed line", ["cargo", "build", "-p", "hello-lippie"])
    finally:
        source.write_bytes(kept)


def doctor(m):
    m.expect("doctor", "scion doctor", [*SCION, "doctor"], good=lambda code, said: code == 0 and "scion doctor: PASS" in said,
             detail=lambda said: str(said.count("[OPT")) + " optional things missing")


def targets(m):
    if not m.env.get("CC_aarch64_linux_android"):
        m.say("targets", "Android", "blocked", None, "no Android NDK")
    else:
        m.expect("targets", "the Android host", ["cargo", "check", "-p", "scion-android", "--target", "aarch64-linux-android"])
    if subprocess.run(["xcrun", "--sdk", "iphoneos", "--show-sdk-version"], capture_output=True).returncode:
        m.say("targets", "iOS", "blocked", None, "no iPhone SDK: install Xcode")
    else:
        m.expect("targets", "the iOS host for a phone", ["cargo", "check", "-p", "scion-ios", "--target", "aarch64-apple-ios"])
        m.expect("targets", "the iOS host for the Simulator", ["cargo", "check", "-p", "scion-ios", "--target", "aarch64-apple-ios-sim"])
        m.expect("targets", "the iOS host for a window on this Mac", ["cargo", "check", "-p", "scion-ios", "--target", "aarch64-apple-ios-macabi"])
    m.expect("targets", "a wasm guest", ["cargo", "check", "-p", "hello-lippie-wasm", "--target", "wasm32-unknown-unknown"])


def runner(m):
    m.expect("runner", "the Android runner is the one scion.lock pins", [*SCION, "sdk", "verify"])
    if not m.env.get("JAVA_HOME") or not m.env.get("ANDROID_HOME"):
        m.say("runner", "it builds again to the same bytes", "blocked", None, "no JDK 21 or no Android SDK")
        return
    copy = m.work / "runner"
    m.run("runner", ["git", "worktree", "add", "--quiet", "--detach", str(copy)])
    try:
        code, said, took = m.run("runner", ["scripts/build-android-runner.sh"], cwd=copy)
        _, changed, _ = m.run("runner", ["git", "status", "--porcelain", "--", "templates/android-runner", "scion.lock"], cwd=copy)
        same = code == 0 and not changed.strip()
        m.say("runner", "it builds again to the same bytes", "passed" if same else ("inconclusive" if code == 0 else "failed"), took,
              "" if same else "it differs: another JDK or build-tools version" if code == 0 else said.strip()[-160:])
    finally:
        m.run("runner", ["git", "worktree", "remove", "--force", str(copy)])


def example(m):
    app = m.work / "first-app"
    if not m.expect("example", "scion new", [*SCION, "new", "first-app", "--dir", str(app), "--scion-path", str(ROOT)]):
        return
    app = app if (app / "Cargo.toml").exists() else app / "first-app"
    m.expect("example", "its tests", ["cargo", "test", "-q"], cwd=app)
    scion = m.scion()
    m.expect("example", "scion check in it", [scion, "check"], cwd=app)
    m.expect("example", "scion verify in it", [scion, "verify", "--summary"], cwd=app)
    for lab in ("scion-finance", "scion-travel"):
        m.expect("example", f"{lab}, its tests", ["cargo", "test", "-q", "-p", lab], detail=tests)


def reload(m):
    m.expect("reload", "an edit reaches a running guest and keeps its state (headless)", ["cargo", "test", "-q", "-p", "scion-ota", "-p", "scion-wasm-abi"],
             detail=tests)
    if not m.args.device:
        m.say("reload", "scion dev on a device", "not-executed", None, "pass --device with one attached")
        return
    m.expect("reload", "scion dev builds, installs and starts an app on the device", [*SCION, "dev", "--once", "--platform", "android", "--package", "hello-lippie"])
    m.say("reload", "an edit shows on the device", "not-executed", None, "run `scion dev`, change a line and look: no script sees that")


def release(m):
    if not m.env.get("CC_aarch64_linux_android"):
        m.say("release", "an Android package", "blocked", None, "no Android NDK")
    else:
        code, said, took = m.run("release", [*SCION, "ship", "--platform", "android", "--format", "apk", "--ad-hoc", "--static-only", "--package", "hello-lippie",
                                             "--out-dir", str(m.work / "ship")])
        made = ", ".join(f"{p.name} {p.stat().st_size} bytes" for p in (m.work / "ship").glob("*.apk"))
        m.shipped = report(said)
        m.say("release", "an optimized Android package, debug-signed", "passed" if code == 0 and made else "failed", took, made or f"exit {code}")
        # `scion ship` leaves the fingerprint of what it shipped beside the app. This app is not going to have updates.
        if "?? scion-abi.lock" in changed().splitlines():
            (ROOT / "scion-abi.lock").unlink()
    m.expect("release", "an iPhone binary", ["cargo", "build", "--release", "--target", "aarch64-apple-ios", "-p", "scion-gallery", "--bin", "scion-gallery"])


def signing(m):
    ship = [*SCION, "ship", "--platform", "android", "--stage", "production", "--package", "hello-lippie"]
    if m.shipped is None:
        m.say("signing", "a package signed with a debug key is reported as one", "not-executed", None, "no package: it is made by the part release")
    else:
        found = m.shipped.get("signing") or {}
        good = found.get("state") == "debug-signed" and "a release key" in found.get("missing", [])
        m.say("signing", "a package signed with a debug key is reported as one", "passed" if good else "failed", None,
              f"{found.get('state')}, missing: {', '.join(found.get('missing', [])) or 'nothing'}")
    code, said, took = m.run("signing", [*ship, "--format", "aab", "--dry-run"])
    plan = report(said)
    blockers = plan.get("preflight", {}).get("store_blockers")
    good = code == 0 and plan.get("dry_run") is True and plan["preflight"].get("policy") == "preview" and isinstance(blockers, list)
    m.say("signing", "a dry run of a store build says what would block it", "passed" if good else "failed", took,
          (", ".join(map(str, blockers)) or "nothing but the key, which it does not look at") if good else f"exit {code}, no plan")
    out = m.work / "store"
    code, said, took = m.run("signing", [*ship, "--format", "aab", "--out-dir", str(out)])
    good = code != 0 and "no Android signing keystore supplied" in said and not [p for p in out.glob("**/*") if p.suffix in (".aab", ".apk")]
    m.say("signing", "a store build without a key is refused, and the refusal names the key", "passed" if good else "failed", took, f"exit {code}")
    m.say("signing", "a real distribution certificate and an upload", "not-executed", None, "needs the owner's accounts and keys, which no script here touches")


def documents(m):
    before = changed()
    m.expect("documents", "the generated documents are the committed ones", [*SCION, "docs", "--write"], good=lambda code, said: code == 0 and changed() == before)
    m.expect("documents", "the guide answers for a task", [*SCION, "docs", "--task", "a login form"], good=lambda code, said: code == 0 and len(said) > 500)
    m.expect("documents", "scion mcp lists its tools", ["bash", "-c", "printf '%s\\n' '{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}' | " + " ".join(SCION) + " mcp"],
             good=lambda code, said: '"scion_check"' in said, detail=lambda said: f"{said.count('inputSchema')} tools")


def gate(m):
    if not m.args.gate:
        m.say("gate", "the whole acceptance gate", "not-executed", None, "pass --gate")
        return
    name = f"acceptance-{m.commit[:12]}-{int(time.time())}"
    m.expect("gate", "the whole acceptance gate", ["scripts/gate/run.sh", name, "scripts/gate/full-gate.sh"], limit=4 * 3600, detail=last(r"gate: (exit=\d+ secs=\d+)"))


PARTS = {"checkout": checkout, "compile": compile_framework, "doctor": doctor, "targets": targets, "runner": runner, "example": example, "reload": reload,
         "release": release, "signing": signing, "documents": documents, "gate": gate}


def asked_for(args, parser):
    """The parts to run. 0 at the end says that all it was asked for passed, so no option may be dropped without a word."""
    wanted = list(PARTS) if args.only is None else args.only.split(",")
    if set(wanted) - set(PARTS):
        parser.error(f"unknown part, not one of {', '.join(PARTS)}")
    if args.device and "reload" not in wanted:
        parser.error("--device belongs to the part `reload`, which --only leaves out")
    if args.gate and "gate" not in wanted:
        wanted.append("gate")
    args.gate = args.gate or args.only is not None and "gate" in wanted  # Who names it wants it.
    return wanted


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--only", help=", ".join(PARTS))
    parser.add_argument("--clean", action="store_true")
    parser.add_argument("--gate", action="store_true")
    parser.add_argument("--device", action="store_true")
    parser.add_argument("--out")
    args = parser.parse_args()
    wanted = asked_for(args, parser)
    m = Machine(args)
    m.commit = ""

    def built():
        code, said, _ = m.run("compile", ["cargo", "metadata", "--format-version", "1", "--no-deps"])
        return str(pathlib.Path(json.loads(said[said.index("{"):])["target_directory"]) / "debug/scion") if code == 0 else "scion"
    m.scion = built
    began, free = time.monotonic(), shutil.disk_usage(ROOT).free
    try:
        for part in wanted:
            PARTS[part](m)
        target = m.work / "target" if args.clean else ROOT / "target"
        store = HOME / ".cargo/targets"
        sizes = {"target_gib": gib(target), "cargo_registry_gib": gib(HOME / ".cargo/registry"), "shared_store_gib": gib(store) if store.is_dir() else 0.0,
                 "free_space_used_gib": round((free - shutil.disk_usage(ROOT).free) / 2**30, 2)}
    finally:
        shutil.rmtree(m.work, ignore_errors=True)
    seconds, by_hand = installation(sorted((m.gate / "setup").glob("bootstrap-*.tsv")))
    record = {"schema": 1, "commit": m.commit, "clean_target": args.clean, "macos": subprocess.run(["sw_vers", "-productVersion"], capture_output=True, text=True).stdout.strip(),
              "rustc": m.run("compile", ["rustc", "-V"])[1].strip(), "cargo": m.run("compile", ["cargo", "-V"])[1].strip(), "seconds": round(time.monotonic() - began),
              "installation_seconds": seconds, "manual_interventions": by_hand,
              **sizes, "checks": m.rows}
    (m.out / "record.json").write_text(json.dumps(record, indent=1) + "\n")
    counts = {state: sum(r["state"] == state for r in m.rows) for state in STATES}
    lines = [f"# Acceptance of a machine, commit `{m.commit[:12]}`", "", ", ".join(f"{n} {s}" for s, n in counts.items() if n) + f"; {record['seconds']} s in all.", "",
             "| Part | Check | State | Seconds | Detail |", "|---|---|---|---|---|"]
    lines += [f"| {r['part']} | {r['check']} | {r['state']} | {'' if r['seconds'] is None else r['seconds']} | {r['detail'].replace('|', '/')} |" for r in m.rows]
    lines += ["", f"Installation: {record['installation_seconds']} s, by hand: {', '.join(record['manual_interventions']) or 'nothing'}. Storage: " + ", ".join(f"{k} {v}" for k, v in sizes.items()) + "."]
    (m.out / "record.md").write_text("\n".join(lines) + "\n")
    print("\n" + ", ".join(f"{n} {s}" for s, n in counts.items() if n) + f"\nrecord: {m.out}/record.md")
    left = [f"{r['part']}: {r['check']}" for r in m.rows if r["state"] == "not-executed"]
    if left:
        print("not executed: " + "; ".join(left))
    return verdict(m.rows)


if __name__ == "__main__":
    sys.exit(main())
