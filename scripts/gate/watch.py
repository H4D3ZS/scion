#!/usr/bin/env python3
"""Watches one round of the gate from outside, for round.sh. usage: watch.py <name> <pid of the round> <worktree> <commit>

Writes watch.jsonl (samples and the times of the steps) and standing.json into $SCION_GATE_HOME/rounds/<name>/. The
standing comes from preconditions and from what else happened on the machine. No exit status and no failed step is read
here, so a round cannot be thrown away because of its result.

A round is VOID if, while it held the build lock, a compiler ran that was not its own, or somebody else had a guarded
build; if the worktree's HEAD, its git link, its gate scripts, the storage guard or the Cargo binary changed, also for a
second; if the tree was dirty at the start or was not at <commit>; if 20 GiB or less was free at the start; if the
storage guard ended it; or if this watcher lost sight of it for more than 30 seconds.

A process is the round's own if it descends from the round, or shares a process group with one that does. Processes are
known by pid AND start time, because macOS reuses pids within a round of this length.
"""
import hashlib, json, os, pathlib, re, shutil, subprocess, sys, time

name, root_pid, worktree, WANT = sys.argv[1], int(sys.argv[2]), sys.argv[3], sys.argv[4]
home = pathlib.Path.home(); gate_home = pathlib.Path(os.environ.get("SCION_GATE_HOME", home / ".scion-gate"))
logs = gate_home / "logs"; out = gate_home / "rounds" / name
root_name = pathlib.Path(worktree).name  # What the Cargo fork names a build root after when git does not answer.
cargo = shutil.which("cargo") or str(home / ".cargo/bin/cargo")
gate_log, guard_log, mark = logs / f"{name}.log", logs / "guard.jsonl", logs / f"{name}.storage"
BUILDERS = {"cargo", "cargo-clippy", "rustc", "clippy-driver", "rustdoc", "java", "javac", "gradle", "kotlinc", "xcodebuild",
            "swiftc", "swift-frontend", "swift-build", "clang", "ld", "rust-analyzer"}
BUILDERS = set(os.environ.get("SCION_WATCH_BUILDERS", "").split()) or BUILDERS  # test_watch.py looks for a name of its own.
stream = (out / "watch.jsonl").open("a")

def say(kind, **more):
    stream.write(json.dumps({"t": time.strftime("%H:%M:%S"), "epoch": round(time.time(), 1), "kind": kind, **more}) + "\n"); stream.flush()
def run(*command):
    try: return subprocess.run(command, capture_output=True, text=True, errors="replace").stdout.strip()
    except OSError: return ""
def sha(path):
    return hashlib.sha256(pathlib.Path(path).resolve().read_bytes()).hexdigest()[:16]
def free(): return round(shutil.disk_usage(home).free / 2**30, 1)
def git_link():
    """Where the worktree's .git file points, and which directories that is now: a rename changes one or the other."""
    try: link = pathlib.Path(worktree, ".git").read_text().split("gitdir:")[1].strip()
    except (OSError, IndexError): return ["unreadable", None, None, None]
    ids = [p.stat().st_ino if p.exists() else None for p in (pathlib.Path(worktree), pathlib.Path(link), pathlib.Path(link).parents[2])]
    return [link, *ids]
def build_roots(): return sorted(p.name for p in (home / ".cargo/targets").glob(f"{root_name}-*"))
def gate_scripts(): return sorted(p for p in pathlib.Path(worktree, "scripts/gate").rglob("*") if p.is_file() and "__pycache__" not in p.parts)
def quick():
    """Cheap enough for every sample, so a change that is undone within seconds counts too."""
    def ident(p):
        try: st = os.stat(p); return [st.st_ino, st.st_size, st.st_mtime_ns]
        except OSError: return None
    try: head = (pathlib.Path(git_link()[0]) / "HEAD").read_text().strip()
    except OSError: head = None
    return {"head": head, "cargo_sha": ident(cargo), "guard_sha": ident(gate_home / "bin/scion-guard"),
            "gate_sha": [ident(p) for p in gate_scripts()]}
def pinned():
    return {"head": run("git", "-C", worktree, "rev-parse", "HEAD"), "git_link": git_link(), "build_roots": build_roots(),
            "cargo_sha": sha(cargo), "guard_sha": sha(gate_home / "bin/scion-guard"), "gate_sha": [sha(p) for p in gate_scripts()]}
def facts():
    return {**pinned(), "dirty": run("git", "-C", worktree, "status", "--porcelain"),
            "target_exists": pathlib.Path(worktree, "target").exists(), "free_gib": free(),
            "load": [round(x, 1) for x in os.getloadavg()], "swap": run("sysctl", "-n", "vm.swapusage"),
            "power": run("pmset", "-g", "batt").replace("\n", " "), "guard_lines": sum(1 for _ in guard_log.open()) if guard_log.exists() else 0}

quick_before = quick(); before = facts(); say("before", **before)
mine, groups, foreign, earlier, changed = set(), {root_pid}, {}, {}, set()
def sample(locked):
    rows = {}
    for line in run("ps", "-axo", "pid=,ppid=,pgid=,lstart=,comm=").splitlines():
        m = re.match(r"\s*(\d+)\s+(\d+)\s+(\d+)\s+(\S+ +\S+ +\S+ +\S+ +\S+)\s+(.*)", line)
        if m: rows[int(m[1])] = (int(m[2]), int(m[3]), m[4], m[5])
    now = {p for p, (pp, g, began, _) in rows.items() if (p, began) in mine or p in (root_pid, os.getpid())}
    grew = True
    while grew:
        groups_now = {rows[p][1] for p in now} | {root_pid}
        fresh = {p for p, (pp, g, *_) in rows.items() if p not in now and (pp in now or g in groups_now)}
        now |= fresh; grew = bool(fresh)
    mine.update((p, rows[p][2]) for p in now if p in rows)
    for p, (pp, g, began, comm) in rows.items():
        if p in now or os.path.basename(comm) not in BUILDERS: continue
        into = foreign if locked else earlier
        if (p, began) in into: into[p, began]["last"] = time.strftime("%H:%M:%S"); continue
        cwd = [l[1:] for l in run("lsof", "-a", "-p", str(p), "-d", "cwd", "-Fn").splitlines() if l.startswith("n")]
        row = {"pid": p, "ppid": pp, "pgid": g, "began": began, "cwd": cwd[:1], "command": run("ps", "-ww", "-o", "command=", "-p", str(p))[:400],
               "comm": comm, "parent": run("ps", "-ww", "-o", "command=", "-p", str(pp))[:200], "last": time.strftime("%H:%M:%S")}
        into[p, began] = row; say("foreign" if locked else "before_lock", **row)

steps = tick = position = 0; lowest = before["free_gib"]; gap = 0.0; previous = time.time(); locked_at = None; guard_at_lock = before["guard_lines"]; finished = own_root = False
while True:
    try: os.kill(root_pid, 0)
    except ProcessLookupError: break
    if (out / "gate-done").exists(): finished = True; break
    if locked_at is None and gate_log.exists(): locked_at = time.time(); guard_at_lock = (sum(1 for _ in guard_log.open()) if guard_log.exists() else 0); say("lock", free=free())  # The wrapper opens the log once it holds the lock.
    sample(locked_at is not None)
    for k, v in quick().items():
        if v != quick_before[k] and k not in changed: changed.add(k); say("pin_changed", what=k, now=v)
    link_now, roots_now = git_link(), build_roots()   # Every sample: a rename that is undone within seconds counts too.
    if link_now != before["git_link"] and "git_link" not in changed: changed.add("git_link"); say("link_changed", link=link_now)
    if roots_now != before["build_roots"] and "build_roots" not in changed: changed.add("build_roots"); say("roots_changed", roots=roots_now)
    if gate_log.exists():
        with gate_log.open(errors="replace") as f: f.seek(position); text = f.read(); position = f.tell()
        if f"/.cargo/targets/{root_name}-" in text: own_root = True
        for line in text.splitlines():  # The command of a step only, never its exit status.
            if line.startswith("=== ") and not line.startswith("=== exit"):
                steps += 1; say("step", n=steps, command=line[4:160], load=round(os.getloadavg()[0], 1), free=free())
    tick += 1; lowest = min(lowest, free())
    if tick % 20 == 0:
        say("load", load=round(os.getloadavg()[0], 1), free=free())
        changed |= {k for k, v in pinned().items() if v != before[k]}
    time.sleep(1.0); now = time.time(); gap = max(gap, now - previous); previous = now

after = facts(); say("after", **after)
entries = [json.loads(l) for l in guard_log.open()][guard_at_lock:] if guard_log.exists() else []
others = [e for e in entries if "full-gate.sh" not in " ".join(map(str, e.get("command", [])))]
void = []
building = [f for f in foreign.values() if not re.search(r"\bcargo (metadata|--version|locate-project)", f["command"])]
if building: void.append(f"{len(building)} build process(es) that are not this round's")
if others: void.append(f"{len(others)} guarded build(s) by someone else")
changed |= {k for k in ("head", "git_link", "build_roots", "cargo_sha", "guard_sha", "gate_sha") if before[k] != after[k]}
void += [f"{k} changed during the round" for k in sorted(changed)]
if before["head"] != WANT or after["head"] != WANT: void.append("git did not answer with the candidate in the worktree, before or after")
if None in before["git_link"]: void.append("the worktree's git link led nowhere at the start")
if own_root: void.append("it built in a root named after the worktree, so git had stopped answering Cargo")
if before["dirty"]: void.append("the tree was dirty before the round")
if before["free_gib"] <= 20: void.append("20 GiB or less was free at the start")
if mark.exists() and mark.stat().st_size: void.append("the storage guard ended it")
if not finished: void.append("the watcher lost the round before it ended")
if gap > 30: void.append(f"the watcher was blind for {gap:.0f} s")
(out / "standing.json").write_text(json.dumps({"round": name, "standing": "VOID" if void else "clean", "why": void, "samples": tick,
    "longest_gap_s": round(gap, 1), "steps_seen": steps, "lowest_free_gib": lowest, "waited_for_lock_s": round((locked_at or time.time()) - json.loads(open(out / "watch.jsonl").readline())["epoch"]),
    "foreign": list(foreign.values()), "builds_before_the_lock": list(earlier.values()), "other_guarded_builds": others, "before": before, "after": after}, indent=1) + "\n")
