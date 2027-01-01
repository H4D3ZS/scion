#!/usr/bin/env python3
"""usage: count_rows.py <commit before> [<commit after>]     Is it more work than before?

Counts the processor instructions of building 1,000 and 8,000 rows, of their first frame, of leaving the app and of going dark, in a
build as an app ships it, and holds the second commit (this checkout, if there is none) to the first.

Instructions and not time: on one Mac the time of the same program was between 134 and 385 ms within minutes, whatever else ran. The
instructions of one process are up to 2.8 % away from those of the next, mostly above: the kernel is counted as well, and a hash map is
laid out anew in each process. So each program runs in eight processes, in turn with the other one, and the lowest count of a step is
taken. Among 21 processes of one program two sets of eight were at most 0.5 % apart, and 1.0 % for leaving. The limits are twice that:

    1 %    for building, the first frame and going dark,
    2 %    for leaving,

and it has to be 0.15 million instructions at least, so that a step that does next to nothing raises no alarm.

More instructions can come from the compiler as well as from a line of the code. It is more for the phone to do either way.

Without `devtools`, and that matters: a loop of the developer tools, which no app ships, once made up seven tenths of a figure here.
Each number stands for its number of rows. If the cost of a row is not about the same at both sizes, something walks over all rows for
each of them, and the script says so.

Ends with 0 when no step is over its limit, with 1 when one is, and with 2 when there is no result.

Builds in one place, `target/count-rows`, and uses it again, so that it does not fill the disk. macOS only: the counter is
`proc_pid_rusage`. Needs no quiet and no device.
"""
import concurrent.futures, ctypes, json, os, pathlib, shutil, subprocess, sys

LIMITS = {"building": 1.0, "first frame": 1.0, "leaving": 2.0, "going dark": 1.0}
LEAST, PROCESSES, AT_ONCE = 0.15, 8, 4
SHAPES, SIZES = ("keyed", "plain"), (1000, 8000)
HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent.parent
PLACE = ROOT / "target/count-rows"
LIBC = ctypes.CDLL(None)


def no_result(why):
    """Ends with 2. What could not be counted is neither more work nor as much as before."""
    print(f"no result: {why}", file=sys.stderr)
    sys.exit(2)


def instructions(pid):
    """`ri_instructions` of `rusage_info_v4`: 16 bytes of a name, and then 64-bit numbers, of which it is number 29."""
    into = (ctypes.c_uint64 * 64)()
    if LIBC.proc_pid_rusage(pid, 4, into) != 0:
        raise RuntimeError("the system does not say how many instructions a process took")
    return into[31]


def count(program, shape, rows):
    """Step -> the lowest of its counts in one process, in millions."""
    child = subprocess.Popen([program, shape, str(rows)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    counts, began = {}, None
    for line in child.stdout:
        now = instructions(child.pid)
        if began is None:
            began = now
        else:
            counts.setdefault(line.strip(), []).append((now - began) / 1e6)
            began = None
        child.stdin.write("\n")
        child.stdin.flush()
    if child.wait() != 0:
        raise RuntimeError(f"{program} {shape} {rows} did not come to its end")
    if counts.keys() != LIMITS.keys():
        raise RuntimeError(f"{program} {shape} {rows} told of {sorted(counts)}, and not of {sorted(LIMITS)}")
    return {step: min(all_) for step, all_ in counts.items()}


def count_both(programs):
    """For each of two programs (shape, rows) -> step -> millions. In turn, so that what else this Mac does meets both."""
    runs = [(at, shape, rows) for _ in range(PROCESSES) for shape in SHAPES for rows in SIZES for at in (0, 1)]
    found = ({}, {})
    with concurrent.futures.ThreadPoolExecutor(AT_ONCE) as pool:
        for (at, shape, rows), steps in zip(runs, pool.map(lambda run: count(programs[run[0]], *run[1:]), runs)):
            known = found[at].setdefault((shape, rows), steps)
            known.update({step: min(known[step], now) for step, now in steps.items()})
    return found


def build(tree):
    """The program of `tree`. A commit from before it existed gets the one that is here."""
    package = tree / "benchmarks/perf/ships"
    if package != HERE / "ships":
        shutil.rmtree(package, ignore_errors=True)
        shutil.copytree(HERE / "ships", package, ignore=shutil.ignore_patterns("target"))
    out = subprocess.run(["cargo", "build", "--release", "--offline", "--message-format=json"], cwd=package, stdout=subprocess.PIPE, text=True,
                         env={**os.environ, "CARGO_TARGET_DIR": str(PLACE / "units")})
    if out.returncode != 0:
        no_result(f"{tree} does not build")
    made = [json.loads(line) for line in out.stdout.splitlines()]
    return [one["executable"] for one in made if one.get("executable")][-1]


def main():
    if not 2 <= len(sys.argv) <= 3 or sys.argv[1].startswith("-"):
        no_result(__doc__)
    programs = []
    PLACE.mkdir(parents=True, exist_ok=True)
    for at, commit in enumerate(sys.argv[1:] + [None] * (3 - len(sys.argv))):
        tree, program = ROOT, PLACE / f"program-{at}"
        if commit:
            tree = PLACE / "tree"
            subprocess.run(["git", "-C", ROOT, "worktree", "add", "--quiet", "--detach", "--force", tree, commit], check=True)
        try:
            shutil.copy(build(tree), program)
        finally:
            if commit:
                subprocess.run(["git", "-C", ROOT, "worktree", "remove", "--force", tree], check=True)
        programs.append(program)
    sys.exit(compare(programs))


def compare(programs):
    """Prints both, and returns 1 when a step of the second is over its limit."""
    before, after = count_both(programs)
    over = []
    print(f"{'millions of instructions':34}{'before':>10}{'after':>10}{'':>10}   limit")
    for (shape, rows), steps in after.items():
        for step, now in steps.items():
            was, limit = before[shape, rows][step], LIMITS[step]
            change = (now / was - 1) * 100
            is_over = change > limit and now - was > LEAST
            over += [f"{shape}, {rows} rows, {step}"] * is_over
            print(f"{shape:6}{rows:>6} rows, {step:14}{was:>11.2f}{now:>10.2f}{change:>+9.2f} %   {limit} %{'  OVER' if is_over else ''}")
    small, large = SIZES
    for shape in SHAPES:
        for step in ("building", "first frame", "going dark"):
            each = [after[shape, rows][step] * 1e3 / rows for rows in SIZES]
            if each[1] > 1.25 * each[0]:
                print(f"{shape}, {step}: a row costs {each[0]:.1f} thousand at {small} rows and {each[1]:.1f} at {large}: something walks over all rows for each")
    print("more work: " + "; ".join(over) if over else "no step is over its limit")
    return 1 if over else 0


if __name__ == "__main__":
    try:
        main()
    except Exception as error:
        no_result(f"{type(error).__name__}: {error}")
