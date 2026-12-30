#!/usr/bin/env python3
"""usage: idle.py <pid> <seconds> <mark>    Ends the job <pid> and all it started once they have done next to nothing for <seconds>.
       idle.py --end <pid>              Ends them now.

A job held the build lock for an hour while six others waited: it had opened an app in a window and waited for somebody to close
it. Doing something means that a process came or went, or that all together used two hundredths of a processor. When it ends a job, it says
which programs were waiting and creates <mark>. It ends processes by their number and never by their name: every checkout builds into the
same folder and starts programs of the same names.
"""
import os, signal, subprocess, sys, time

BUSY = 0.02  # of one processor


def seconds(text):
    """`ps` writes 1-02:03:04.56, 02:03:04 or 3:04.56."""
    days, _, clock = text.rpartition("-")
    parts = [float(part) for part in clock.split(":")]
    return int(days or 0) * 86400 + sum(part * 60 ** at for at, part in enumerate(reversed(parts)))


def tree(root):
    """Every living process below `root` and itself: number -> (processor seconds, command)."""
    out = subprocess.run(["ps", "-axo", "pid=,ppid=,time=,command="], capture_output=True, text=True, errors="replace").stdout
    rows = [line.split(None, 3) for line in out.splitlines()]
    children, found = {}, {}
    for pid, parent, *_ in rows:
        children.setdefault(int(parent), []).append(int(pid))
    every = {int(row[0]): (seconds(row[2]), row[3] if len(row) > 3 else "") for row in rows}
    pending = [root]
    while pending:
        pid = pending.pop()
        if pid in every:
            found[pid] = every[pid]
            pending += children.get(pid, [])
    return found


def end(root):
    for how, wait in ((signal.SIGTERM, 5), (signal.SIGKILL, 0)):
        living = tree(root) if how == signal.SIGTERM else {pid: 0 for pid in living if alive(pid)}
        for pid in living:
            try:
                os.kill(pid, how)
            except ProcessLookupError:
                pass
        until = time.time() + wait
        while time.time() < until and any(alive(pid) for pid in living):
            time.sleep(0.1)


def alive(pid):
    try:
        os.kill(pid, 0)
        return True
    except ProcessLookupError:
        return False
    except PermissionError:
        return True


def main(args):
    if args[0] == "--end":
        return end(int(args[1]))
    root, limit, mark = int(args[0]), float(args[1]), args[2]
    before, since = tree(root), time.time()
    while alive(root):
        time.sleep(max(0.2, limit / 20))
        now = tree(root)
        used = sum(cpu for cpu, _ in now.values()) - sum(cpu for cpu, _ in before.values())
        for_long = time.time() - since
        if now.keys() != before.keys() or used > BUSY * max(for_long, limit / 2):
            before, since = now, time.time()
        elif for_long >= limit:
            parents = {int(line) for line in subprocess.run(["ps", "-axo", "ppid="], capture_output=True, text=True).stdout.split()}
            waiting = [command for pid, (_, command) in now.items() if pid not in parents]
            open(mark, "w").close()
            print(f"=== ENDED: it did nothing for {limit:.0f} s and held the build lock. Waiting: {'; '.join(waiting)[:600]}", flush=True)
            return end(root)


if __name__ == "__main__":
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    main(sys.argv[1:])
