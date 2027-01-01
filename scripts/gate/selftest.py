#!/usr/bin/env python3
"""Proves that the gate hides no failure. Compiles nothing and touches nothing outside a temporary home. Under a minute.

1. full-gate.sh runs with a stand-in for every tool: once with all of them succeeding, when it must exit 0, and then once
   for each command it ran, with that one failing, when it must not.
2. Its output goes into a pipe, which would report the status of the pipe: it has to warn, and its last line to say FAILED.
3. run.sh, storage.sh and the Cargo shim run against a disk that is full before the start, or in the middle of a suite:
   that is exit 75 and says so, and is not a failed test. The shim also finds the real Cargo behind a test's stand-in.
4. Jobs that wait for the lock run in the order they came, a reserved one goes next although it came later, and one that waits
   for somebody while it holds the lock is ended.
5. The parts of the gate are the whole of it, and in-parts.sh passes when each of them did, and not when one did not.
6. reclaim.sh, against folders of different ages: it takes the stale build units and the stale harnesses, spares the fresh
   ones, shared-deps and every other project's folder, and names what it removed and whose folder it is.
7. detached.sh writes the pid of its job before the job runs anything, and says so, so that a job which was killed can be
   told from one that is still waiting: the pid is there and no end mark is.
8. space.sh, against a stand-in process tree and a stand-in disk: one sample names the job that holds the lock and not the
   one waiting for it; a fall, sudden or a gigabyte at a time, makes it write the size of each place that could hold the
   room; and a second recorder on one file refuses rather than tearing the first one's rows.
"""
import os, re, shutil, subprocess, sys, tempfile, time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
# What reports, cleans up or asks, and so may fail without failing the gate. Formatting is a documented exception.
MAY_FAIL = re.compile(r"^(pgrep|sleep|df|du|cargo (--version|metadata|fmt)|rustup)\b")
TOOLS = "cargo rustc python3 rustup java keytool curl sleep caffeinate".split()
STAND_IN = r'''#!/bin/bash
name=$(basename "$0"); all="$*"
line=$(sed -E "s#$HOME#~#g; s#tmp\.[A-Za-z0-9]+#TMP#g" <<< "$name ${all//$'\n'/ }"); echo "$line" >> "$HOME/ran"
[ "$line" = "${FAIL:-}" ] && [ "$(grep -cxF -e "$line" "$HOME/ran")" = "$NTH" ] && { echo "error: planted"; exit 9; }
[ "$name $1" = "rustup which" ] && echo "$HOME/tools/cargo"
exit 0
'''
REFUSED = ("scion storage guard: refused: 12.00 GiB are free and 10.00 GiB must stay free: no new builds below 15.00 GiB; "
           "see `scion storage`")
GUARD = f'''#!/bin/bash
case "$*" in *--json*) echo '{{ "free_before": 12884901888, "reserve_bytes": 10737418240, }}'; exit 75;; esac
full=${{FULL:-}}; [ "$full" = start ] || {{ [ "$full" = inside ] && [[ "$*" != *" -- "* ]]; }} && {{ echo '{REFUSED}' >&2; exit 75; }}
while [ $# -gt 0 ] && [ "$1" != -- ]; do shift; done; shift; [ $# = 0 ] && exit 0
"$@" & child=$!; trap 'kill $child; exit 143' TERM; wait $child
'''


def write(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)
    path.chmod(0o755)


def home(stand_in_shim):
    """A home with stand-ins for the tools, a JDK and an SDK, and a clean checkout that holds this directory's scripts."""
    h = Path(tempfile.mkdtemp(prefix="scion-selftest-")).resolve()
    repo = h / "checkout"
    for name in TOOLS:
        write(h / "tools" / name, STAND_IN)
    sdk = h / "Library/Android/sdk"
    write(sdk / "platform-tools/adb", STAND_IN)
    write(sdk / "ndk/1.0/toolchains/llvm/prebuilt/host/bin/aarch64-linux-android37-clang", STAND_IN)
    (h / "tmp").mkdir()
    shutil.copytree(HERE, repo / "scripts/gate", ignore=shutil.ignore_patterns("__pycache__"))
    if stand_in_shim:
        write(repo / "scripts/gate/bin/cargo", STAND_IN)
    write(h / ".scion-gate/jdk", f"{h}/jdk\n")  # env.sh has found it before.
    write(h / "jdk/bin/keytool", STAND_IN)
    write(h / ".scion-gate/bin/scion-guard", GUARD)
    (h / "gitconfig").write_text("[user]\n name = a\n email = a@example.com\n[init]\n defaultBranch = main\n")
    (repo / ".gitignore").write_text("*\n")
    for command in (["init", "-q"], ["commit", "-q", "--allow-empty", "-m", "a"]):
        subprocess.run(["git", *command], cwd=repo, env=env(h), check=True)
    return h


def env(h, **more):
    return {"HOME": str(h), "TMPDIR": f"{h}/tmp", "PATH": f"{h}/tools:/usr/bin:/bin:/usr/sbin:/sbin", "JAVA_HOME": f"{h}/jdk",
            "GIT_CONFIG_GLOBAL": f"{h}/gitconfig", **more}


def gate(fail="", nth=0, *options, script="full-gate.sh"):
    h = home(True)
    try:
        # By its path, as run.sh starts it: `bash` in front would hide that it is not executable.
        done = subprocess.run([str(h / "checkout/scripts/gate" / script), *options], cwd=h, env=env(h, FAIL=fail, NTH=str(nth)),
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace", timeout=120)
        ran = h / "ran"
        return done.returncode, ran.read_text().splitlines() if ran.exists() else [], done.stdout
    finally:
        shutil.rmtree(h, ignore_errors=True)


def full_disk(command, when, room="0"):
    h = home(False)
    try:
        write(h / "checkout/scripts/gate/reclaim.sh", '#!/bin/bash\necho "reclaim $*"\n')
        write(h / "tools/cargo", '#!/bin/bash\n[ "$1" = test ] && exec cargo build\nexit ${CARGO_EXIT:-0}\n')
        done = subprocess.run([str(h / "checkout/scripts/gate/run.sh"), "t", *command], cwd=h, env=env(h, FULL=when, CARGO_EXIT="1" if when == "failed" else "0", SCION_GATE_ROOM=room),
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=60)
        return done.returncode, done.stdout
    finally:
        shutil.rmtree(h, ignore_errors=True)


def reclaimed():
    """What the real reclaim.sh deletes in a home of its own, and what it leaves. Everywhere else in this file the script is
    a stand-in that only echoes, which proves that run.sh calls it and nothing about what it does. It deletes from a folder
    every workstream builds in, so what it spares is worth a test of its own. Asked for on 1 January by the workstream whose
    own job had the same line."""
    h = home(False)
    try:
        own = h / ".cargo/targets/scion-test"
        write(h / "tools/cargo", f'#!/bin/bash\n[ "$1" = metadata ] && exec echo \'{{"build_directory":"{own}","target_directory":"{own}"}}\'\nexit 0\n')
        write(h / "tools/pgrep", "#!/bin/bash\nexit 1\n")  # No compiler runs here, so that guard cannot decide the case.
        # The script reads Cargo's answer through `python3`, and in this home that is a stand-in which parses nothing: with
        # it the script only ever says "Cargo does not say where it builds". This one is the real interpreter.
        write(h / "tools/python3", f'#!/bin/bash\nexec {sys.executable} "$@"\n')
        stale, fresh = time.time() - 7200, time.time()
        made = {"scion-test/debug/build/pkg-stale/out": stale, "scion-test/debug/build/pkg-fresh/out": fresh,
                "scion-test/debug/incremental/a-1": stale, "shared-deps": stale,
                "scion-verify-harness-stale": stale, "scion-verify-harness-fresh": fresh,
                "adder-stale": stale, "scion-perf-stale": stale}
        for where in made:
            (h / ".cargo/targets" / where).mkdir(parents=True, exist_ok=True)
        for where, when in sorted(made.items(), key=lambda kv: -len(kv[0])):  # Children before parents.
            os.utime(h / ".cargo/targets" / where, (when, when))
        done = subprocess.run([str(h / "checkout/scripts/gate/reclaim.sh"), "--locked", "60"], cwd=h, env=env(h),
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=60)
        names = h / ".scion-gate/logs/reclaimed-units.txt"
        return ({where for where in made if (h / ".cargo/targets" / where).exists()}, done.stdout,
                names.read_text() if names.exists() else "")
    finally:
        shutil.rmtree(h, ignore_errors=True)


def detached():
    """A detached job writes its pid before it runs anything, and says so; and a job that is killed leaves that pid behind with no
    end mark, which is the one state a waiting job cannot report for itself. A workstream lost a queued job on 2 January when its
    session ended — no process, no end mark, an empty output file — while every other waiting job survived."""
    h = home(False)
    try:
        said = subprocess.run([str(h / "checkout/scripts/gate/detached.sh"), "slow", "/bin/sleep", "20"], cwd=h, env=env(h),
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=30).stdout
        pid = h / ".scion-gate/logs/slow.pid"
        alive, killed = False, False
        if pid.is_file() and pid.read_text().strip().isdigit():
            number = int(pid.read_text())
            alive = os.path.exists(f"/proc/{number}") or subprocess.run(["kill", "-0", str(number)],
                                                                       capture_output=True).returncode == 0
            os.kill(number, 15); time.sleep(0.3)
            killed = subprocess.run(["kill", "-0", str(number)], capture_output=True).returncode != 0
        return said, pid.is_file(), alive, killed, (h / ".scion-gate/logs/slow.done").exists()
    finally:
        shutil.rmtree(h, ignore_errors=True)


def cannot_start():
    """A job whose command cannot be started is refused before it draws a ticket, rather than taking the lock and exiting 127 a
    second later. A workstream lost its slot on 2 January to a script without its execute bit. An interpreter named first only
    reads its script, so there the file needs to be readable and not executable."""
    h = home(False)
    try:
        script = h / "j.sh"
        script.write_text("#!/bin/bash\necho hi\n")  # deliberately without the execute bit
        def run(*command):
            done = subprocess.run([str(h / "checkout/scripts/gate/run.sh"), "try", *command], cwd=h, env=env(h),
                                  stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=30)
            return done.returncode, done.stdout
        direct = run(str(script))
        missing = run("bash", str(h / "absent.sh"))
        nocmd = run("notacommand-xyz")
        script.chmod(0o755)
        return direct, missing, nocmd
    finally:
        shutil.rmtree(h, ignore_errors=True)


def spaced():
    """One sample from space.sh, and the look it takes when the room falls. The hard part is naming the job that holds the lock:
    it comes from the process tree, because a job in the middle of a compile writes nothing for minutes, and two earlier versions
    of the recorder said "none" while a job held the lock. So `ps` here is a stand-in printing a tree with one holder and one
    waiter, and the test is of the parsing, not of this machine."""
    h = home(False)
    try:
        shared = h / ".cargo/targets/scion-test"
        (shared / "debug").mkdir(parents=True, exist_ok=True)
        (shared / "debug/a").write_bytes(b"x" * 4096)
        for where in ("cache", "swarm"):
            (h / where).mkdir(parents=True, exist_ok=True)
            (h / where / "f").write_bytes(b"y" * 2048)
        # A holder (run.sh whose parent is a lockf) and a waiter (run.sh that is a lockf's own argument).
        write(h / "tools/ps", "#!/bin/bash\ncat <<'EOF'\n"
              "  PID  PPID COMMAND\n"
              "  100     1 /usr/bin/lockf -k -s -t 10 /tmp/cargo.lock /x/scripts/gate/run.sh holder-job bash job.sh\n"
              "  101   100 /bin/bash /x/scripts/gate/run.sh holder-job bash job.sh\n"
              "  200     1 /usr/bin/lockf -k -s -t 10 /tmp/cargo.lock /x/scripts/gate/run.sh waiting-job bash job.sh\n"
              "EOF\n")
        out = h / "space.tsv"
        done = subprocess.run([str(h / "checkout/scripts/gate/space.sh"), "--once", "--last", "30", "--fall", "2", str(out)],
                              cwd=h, env={**env(h), "SCION_SPACE_SHARED": str(shared),
                                          "SCION_SPACE_DIRS": f"{shared} {h / 'cache'} {h / 'swarm'}"},
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=60)
        return out.read_text() if out.exists() else "", done.stdout
    finally:
        shutil.rmtree(h, ignore_errors=True)


def slow_fall():
    """A fall of two gigabytes taken one at a time. The first recorder compared each sample with the one before, so a room that
    went from 25.9 to 16.7 GiB over half an hour on 1 January never set off one look; the fifth reading found that. `df` here
    gives a gigabyte less each time it is asked. Also: a second recorder on one file must refuse, because two of them tore each
    other's rows in that same record."""
    h = home(False)
    try:
        write(h / "tools/df", '#!/bin/bash\nn=$(cat /tmp/scion-selftest-df 2>/dev/null || echo 30)\n'
                              'echo $(( n - 1 )) > /tmp/scion-selftest-df\n'
                              'echo "Filesystem 1024-blocks Used Available Capacity Mounted"\n'
                              'echo "/dev/fake 999999999 1 $(( n * 1048576 )) 1% /"\n')
        (h / "cache").mkdir(parents=True, exist_ok=True)
        Path("/tmp/scion-selftest-df").write_text("30")
        out, where = h / "slow.tsv", {**env(h), "SCION_SPACE_DIRS": str(h / "cache")}
        first = subprocess.Popen([str(h / "checkout/scripts/gate/space.sh"), "--every", "1", "--fall", "2",
                                  "--window", "60", str(out)], cwd=h, env=where,
                                 stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(1.2)
        second = subprocess.run([str(h / "checkout/scripts/gate/space.sh"), "--every", "1", str(out)], cwd=h, env=where,
                                stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=20)
        time.sleep(4)
        first.terminate(); first.wait(timeout=10)
        return out.read_text() if out.exists() else "", second.returncode, second.stdout
    finally:
        Path("/tmp/scion-selftest-df").unlink(missing_ok=True)
        shutil.rmtree(h, ignore_errors=True)


def in_turn():
    """The order in which jobs ran that came while the lock was held, when the caller of the second was killed as it waited; and
    whether a younger job waits for an older one that is alive and asking, and goes once that one has fallen silent for a minute
    instead of waiting for it for ever."""
    h = home(False)
    jobs, tickets = [], h / ".scion-gate/queue"
    try:
        def job(name, command, **more):
            jobs.append(subprocess.Popen([str(h / "checkout/scripts/gate/run.sh"), name, "bash", "-c", command], cwd=h, env=env(h, **more), start_new_session=True,
                                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL))
            return jobs[-1]

        def until(holds):
            end = time.time() + 60
            while not holds() and time.time() < end:
                time.sleep(0.02)

        job("holds", f"until [ -e '{h}/go' ]; do /bin/sleep 0.05; done")
        until((h / ".scion-gate/logs/holds.log").exists)
        for number, name in enumerate("abcdef", 1):
            job(name, f"echo {name} >> '{h}/order'")
            until(lambda: len(list(tickets.iterdir())) == number)
        jobs[2].kill()
        jobs[2].wait()
        (h / "go").touch()
        for one in jobs:
            one.wait(timeout=60)
        older = tickets / f"1.{os.getpid():07d}"
        older.touch()  # This process is alive and older than all of them, and has just asked.
        last = job("g", f"echo g >> '{h}/order'")
        time.sleep(5)  # Several attempts' worth: a job that gives way comes back about once a second.
        waited = "g" not in (h / "order").read_text().split()  # The older one is asking, so g's turn has not come.
        os.utime(older, (time.time() - 120, time.time() - 120))  # Now it has been silent for two minutes.
        last.wait(timeout=60)
        return (h / "order").read_text().split(), waited
    finally:
        for one in jobs:
            try:
                os.killpg(one.pid, 9)
            except ProcessLookupError:
                pass
        shutil.rmtree(h, ignore_errors=True)


def reserved():
    """Whether a job that is reserved goes next although it came last and is not the oldest, whether the reservation is spent
    afterwards, and whether one for a job that never comes lapses instead of starving the machine."""
    h = home(False)
    jobs, tickets, file = [], h / ".scion-gate/queue", h / ".scion-gate/reserved"
    try:
        def job(name, command=None, **more):
            jobs.append(subprocess.Popen([str(h / "checkout/scripts/gate/run.sh"), name, "bash", "-c", command or f"echo {name} >> '{h}/order'"],
                                         cwd=h, env=env(h, **more), start_new_session=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL))
            return jobs[-1]

        def until(holds):
            end = time.time() + 60
            while not holds() and time.time() < end:
                time.sleep(0.02)

        job("holds", f"until [ -e '{h}/go' ]; do /bin/sleep 0.05; done")
        until((h / ".scion-gate/logs/holds.log").exists)
        for number, name in enumerate("abc", 1):
            job(name)
            until(lambda: len(list(tickets.iterdir())) == number)
        file.write_text("b\n")  # The one in the middle, neither the oldest nor the one that asked last.
        (h / "go").touch()
        for one in jobs:
            one.wait(timeout=60)
        went, spent = (h / "order").read_text().split(), not file.exists()
        file.write_text("never\n")  # Nobody of that name will ever ask.
        os.utime(file, (time.time() - 1200, time.time() - 1200))
        late = job("d").wait(timeout=60)
        return went, spent, late, (h / "order").read_text().split()[-1]
    finally:
        for one in jobs:
            try:
                os.killpg(one.pid, 9)
            except ProcessLookupError:
                pass
        shutil.rmtree(h, ignore_errors=True)


def held():
    """What becomes of a job that waits for somebody, of one that works as long, and of one whose caller is stopped: exit status,
    whether the log names what it waited for, and what is left of it."""
    h = home(False)
    try:
        write(h / "tools/python3", f'#!/bin/bash\nexec "{sys.executable}" "$@"\n')
        run = [str(h / "checkout/scripts/gate/run.sh")]
        left = lambda length: subprocess.run(["pgrep", "-f", f"^/bin/sleep {length}$"], capture_output=True, text=True).stdout.split()
        length = {name: 90000 + os.getpid() % 10000 * 3 + at for at, name in enumerate(("waits", "stopped"))}  # Only this test's.

        def job(name, *command, **more):
            return subprocess.Popen([*run, name, *command], cwd=h, env=env(h, **more), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        waits = job("waits", "bash", "-c", f"/bin/sleep {length['waits']} & wait", SCION_GATE_IDLE="2").wait(timeout=60)
        said = f"Waiting: /bin/sleep {length['waits']}" in (h / ".scion-gate/logs/waits.log").read_text()
        works = job("works", "perl", "-e", "$end = time + 6; 1 while time < $end", SCION_GATE_IDLE="2").wait(timeout=60)
        stopped = job("stopped", "bash", "-c", f"/bin/sleep {length['stopped']} & wait")
        end = time.time() + 30
        while not left(length["stopped"]) and time.time() < end:
            time.sleep(0.05)
        began = bool(left(length["stopped"]))
        stopped.terminate()
        return waits, said, works, began and stopped.wait(timeout=60), left(length["waits"]) + left(length["stopped"])
    finally:
        shutil.rmtree(h, ignore_errors=True)


def handed_over(command):
    """How often the real cargo runs when a stand-in before the shim in PATH hands over to it, as some tests make one."""
    h = home(False)
    try:
        shim = h / "checkout/scripts/gate/bin"
        write(h / "own/cargo", f'#!/bin/bash\nexec "{shim}/cargo" "$@"\n')
        try:
            subprocess.run([str(h / "own/cargo"), command], cwd=h, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=20,
                           env=env(h, PATH=f"{h}/own:{shim}:{h}/tools:/usr/bin:/bin:/usr/sbin:/sbin", SCION_STORAGE_GUARDED="1"))
        except subprocess.TimeoutExpired:
            return "no end"
        ran = h / "ran"
        return ran.read_text().splitlines().count(f"cargo {command}") if ran.exists() else 0
    finally:
        shutil.rmtree(h, ignore_errors=True)


def without_a_guard(guard):
    """What the shim does when the storage guard is not there, or is broken: its exit, and whether it blamed the disk."""
    h = home(False)
    try:
        if guard:
            write(h / "other/bin/scion-guard", guard)
        session = subprocess.Popen(["sleep", "30"])
        try:
            done = subprocess.run([str(h / "checkout/scripts/gate/bin/cargo"), "build"], cwd=h, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=20,
                                  env=env(h, SCION_GATE_HOME=f"{h}/other", SCION_STORAGE_GUARDED="1", SCION_STORAGE_MARK=f"{h}/mark", SCION_STORAGE_GUARD_PID=str(session.pid)))
            blamed = "EXHAUSTED" in done.stdout or (h / "mark").exists() or session.poll() is not None or (h / "ran").exists()
            return done.returncode, blamed, done.stdout.strip()
        finally:
            session.kill()
            session.wait()
    finally:
        shutil.rmtree(h, ignore_errors=True)


def main():
    faults = []

    def judge(good, passed, failed):
        print(f"ok    {passed}" if good else f"FAIL  {failed}", flush=True)
        if not good:
            faults.append(failed)

    code, ran, out = gate()
    if code or not ran:
        sys.exit(f"FAIL  the gate exits {code} though nothing failed, after {len(ran)} commands\n{out[-1500:]}\nselftest: FAILED")
    each = [(command, ran[:at].count(command)) for at, command in enumerate(ran, 1) if not MAY_FAIL.search(command)]
    with ThreadPoolExecutor(os.cpu_count() or 4) as pool:
        codes = list(pool.map(lambda one: gate(*one)[0], each))
    hidden = [command[:140] for (command, _), code in zip(each, codes) if code == 0]
    judge(not hidden and len(each) > 50, f"{len(each)} commands: a failure of each reaches the exit status",
          f"{len(hidden)} of {len(each)} commands can fail unseen:\n        " + "\n        ".join(hidden))

    out = gate("cargo audit", 1)[2]  # It is read through a pipe.
    judge(out.startswith("WARNING: the output is a pipe") and out.rstrip().split("\n")[-1].startswith("full-gate: FAILED, 1 step"),
          "into a pipe: it warns, and its last line says FAILED", "a pipe hides the result\n" + out[-600:])

    count = len(re.findall("^part ", (HERE / "full-gate.sh").read_text(), re.M))
    # `rustup which` is asked in every part and is no step.
    steps = lambda commands: [command for command in commands if command != "rustup which cargo"]
    with ThreadPoolExecutor(count + 3) as pool:
        parts = [pool.submit(gate, "", 0, "--part", str(n)) for n in range(1, count + 2)]
        good, bad = (pool.submit(gate, fail, 1, "t", script="in-parts.sh") for fail in ("", "cargo audit"))
    parts = [one.result() for one in parts]
    together = [command for one in parts[:count] for command in steps(one[1])]
    judge(count > 3 and together == steps(ran) and all(one[0] == 0 for one in parts[:count]) and parts[count][0] == 2,
          f"the {count} parts of the gate are the whole of it, and there is no part {count + 1}",
          f"the {count} parts ran {len(together)} commands and the gate {len(steps(ran))}; exits {[one[0] for one in parts]}")
    ends = [(one.result()[0], one.result()[2].rstrip().split("\n")[-1][:18]) for one in (good, bad)]
    judge(ends == [(0, "full-gate: passed"), (1, "full-gate: FAILED;")], "one part after the other: it passes when all did, and fails when a step of one failed",
          f"one part after the other: {ends}\n{good.result()[2][-900:]}")

    ran, waited = in_turn()
    order = "".join(ran)
    judge(order == "acdefg" and waited,
          "jobs run in the order they came, not without their caller, and an older one that is alive is waited for while it asks and stepped over once it has fallen silent",
          f"jobs that came as a to g, b without its caller, ran as {order}; the younger one gave way while the older was still asking: {waited}")

    went, spent, late, after = reserved()
    judge(went == ["b", "a", "c"] and spent and late == 0 and after == "d",
          "a reserved job goes next although it is not the oldest, the reservation is spent, and one for a job that never comes lapses",
          f"jobs a, b, c with b reserved ran as {''.join(went)}; reservation spent: {spent}; after a lapsed one job d exits {late} and the last to run was {after}")

    got = held()
    judge(got == (124, True, 0, 143, []), "a job that waits for somebody is ended and named, one that works is not, and a stopped one leaves nothing",
          f"a job that waits, one that works, one that is stopped: {got}")

    times = [handed_over(command) for command in ("audit", "build")]
    judge(times == [1, 1], "a stand-in for cargo hands over to the shim: the real one runs once",
          f"a stand-in for cargo hands over to the shim: the real one ran {times} times")

    for what, guard, want in (("no storage guard", None, 127), ("a broken storage guard", "#!/bin/bash\necho broken >&2; exit 3\n", 3)):
        got, blamed, said = without_a_guard(guard)
        judge(got == want and not blamed and "nothing is built" in said, f"{what}: exit {got}, nothing is built, and it does not blame the disk",
              f"{what}: exit {got}, expected {want}\n{said[-600:]}")

    suite = ["bash", "-c", "cargo build || { echo 'test a ... FAILED'; exit 101; }"]  # A runner that turns Cargo's words into a failed test.
    for what, when, want, storage in (("a full disk before the start", "start", 75, True), ("a full disk in the middle of a suite", "inside", 75, True),
                                      ("a failed build", "failed", 101, False), ("a good build", "", 0, False)):
        got, out = full_disk(suite, when)
        said = "=== STORAGE EXHAUSTED (exit 75)" in out
        told = all(t in out for t in ("free now 12.0 GiB", "below 15.0 GiB", "debug/incremental", "scion-verify-harness", "storage clean --build"))
        judge(got == want and said == storage and (told or not storage), f"{what}: exit {got}" + (", and it says so" if storage else ""),
              f"{what}: exit {got}, expected {want}\n{out[-1500:]}")
    for when, want in (("start", 75), ("failed", 101), ("", 0)):  # What the job says stays what the job said.
        (got, much), (_, enough) = full_disk(suite, when, "1000000"), full_disk(suite, when)
        judge(got == want and "reclaim --locked 60" in much and "reclaim --" not in enough, f"too little room after exit {want}: it makes room for the next one, and exits {got}",
              f"too little room after exit {want}: exit {got}\n{much[-800:]}")
    left, said, names = reclaimed()
    spared = {"scion-test/debug/build/pkg-fresh/out", "shared-deps", "scion-verify-harness-fresh", "adder-stale", "scion-perf-stale"}
    judge(left == spared, "the cleanup takes the stale units and the stale harness, and spares the fresh ones, shared-deps and every other project's folder",
          f"the cleanup left {sorted(left)}, expected {sorted(spared)}\n{said[-600:]}")
    judge("scion-verify-harness-stale" in said and "scion-test" in said and "every workstream builds in" in said
          and "named in ~/.scion-gate/logs/reclaimed-units.txt" in said,
          "it names what it removed outside the folder, whose folder it is, and where the units it took are written",
          f"the cleanup does not say what it took, whose folder it is, or where the names are:\n{said[-600:]}")
    # The count in the line is of no use to a job that has to compile a crate again; the names are.
    wrote = [line.split("\t") for line in names.splitlines() if line]
    judge(len(wrote) == 1 and wrote[0][1] == "scion-test/debug/build/pkg-stale/out" and "T" in wrote[0][0]
          and "pkg-fresh" not in names, "it writes each build unit it took, with the time, to a file a later job can read",
          f"the file of removed units says {names!r}, expected one line for pkg-stale and none for pkg-fresh")

    direct, missing, nocmd = cannot_start()
    judge(direct[0] == 2 and "execute bit" in direct[1] and missing[0] == 2 and "cannot be read" in missing[1]
          and nocmd[0] == 2 and "not a command" in nocmd[1],
          "a job whose command cannot be started is refused at once, and says which of the three reasons it is",
          f"the three refusals were {direct!r}, {missing!r}, {nocmd!r}")

    told, wrote_pid, was_alive, went = detached()[:4]
    judge(wrote_pid and was_alive and went and "pid " in told,
          "a detached job writes its pid before it runs, says so, and that pid is a process that can be ended",
          f"the detached job said {told!r}; pid file {wrote_pid}, alive {was_alive}, ended {went}")

    recorded, said = spaced()
    rows = [line for line in recorded.splitlines() if line and not line.startswith(("#", "time\t"))]
    fields = rows[0].split("\t") if rows else []
    judge(len(rows) == 1 and len(fields) == 4 and fields[2] == "holder-job" and fields[1].replace(".", "", 1).isdigit(),
          "the recorder takes one sample and names the job that holds the lock, not the one waiting for it",
          f"the recorder wrote {rows!r}, expected one row of four fields naming holder-job\n{said[-400:]}")
    looked = [line for line in recorded.splitlines() if line.startswith("#")]
    places = [line for line in looked if line.startswith("#   ") and " MB  " in line]
    judge(any("was 30" in line and "holder-job" in line for line in looked) and len(places) == 3
          and any("deleted and still open" in line for line in looked),
          "on a fall it writes how far the room fell, whose job was running, the size of each place that could hold it, "
          "and looks for a file that is deleted and still open",
          f"the recorder's look after a fall says {looked!r}, expected a first line, one per place, and the deleted-file look")

    creeping, refused, complaint = slow_fall()
    judge(any(line.startswith("#") and "most room" in line for line in creeping.splitlines()),
          "a room that falls a gigabyte at a time is looked into as well as one that falls at once",
          f"a fall of a gigabyte per sample set off no look; the record was:\n{creeping[-600:]}")
    judge(refused == 2 and "already writing" in complaint,
          "a second recorder on the same file refuses, instead of tearing the first one's rows",
          f"the second recorder exited {refused} saying {complaint!r}")

    print(f"selftest: FAILED, {len(faults)}" if faults else "selftest: passed")
    return 1 if faults else 0


if __name__ == "__main__":
    sys.exit(main())
