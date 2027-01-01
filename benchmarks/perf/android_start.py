#!/usr/bin/env python3
"""How long an app takes from its launch to its first frame on Android, and where the time goes.

    android_start.py --driver <command> [--serial S] [--traces DIR] <package>...

`<command> open <package> --relaunch` has to end the app and start it: this program sends no launch and no touch itself. Each app
is started six times a round, three rounds, and the first start of a round does not count. The time is the system's own, from the
line "Displayed": the launch to the first frame of the window. After each round one more start is traced. That one is slower, and
says only which part of the way is long. Every start makes a new process; the files stay in the page cache.
"""
import argparse
import os
import re
import statistics
import subprocess
import time

ADB = os.path.join(os.environ.get("ANDROID_HOME", os.path.expanduser("~/Library/Android/sdk")), "platform-tools", "adb")
MARK = re.compile(r"-(\d+)\s+\(\s*(\d+|-+)\)\s+\[\d+\]\s+\S+\s+([\d.]+): tracing_mark_write: ([BE])(?:\|(\d+)(?:\|(.*))?)?")


def displayed(text, package):
    """The milliseconds of the newest line about `package`, or None."""
    found = re.findall(r"Displayed " + re.escape(package) + r"/\S+ for user \d+: \+(?:(\d+)s)?(\d+)ms", text)
    return int(found[-1][0] or 0) * 1000 + int(found[-1][1]) if found else None


def slices(text, pid):
    """What the main thread of `pid` did: (begin, milliseconds, depth, name), the times in milliseconds."""
    open_, done = [], []
    for line in text.splitlines():
        mark = MARK.search(line)
        if not mark or int(mark[1]) != pid:
            continue
        at = float(mark[3]) * 1000
        if mark[4] == "B":
            open_.append((at, mark[6] or ""))
        elif open_:
            begin, name = open_.pop()
            done.append((begin, at - begin, len(open_), name))
    return sorted(done)


class Phone:
    def __init__(self, driver, serial):
        self.driver, self.serial = driver, serial

    def adb(self, *args):
        return subprocess.run([ADB, "-s", self.serial, *args], capture_output=True, text=True, errors="replace", timeout=60).stdout

    def start(self, package):
        """Starts it once, and answers with the system's time for it."""
        self.adb("logcat", "-c")
        said = subprocess.run([self.driver, "open", package, "--relaunch"], capture_output=True, text=True, timeout=60)
        for _ in range(40):
            took = displayed(self.adb("logcat", "-d", "-s", "ActivityTaskManager"), package)
            if took:
                return took
            time.sleep(0.25)
        raise SystemExit(f"{package} was not displayed: {said.stdout}{said.stderr}")

    def traced(self, package):
        """One start with a trace, and what its main thread did."""
        self.adb("shell", "atrace", "--async_start", "-c", "-b", "16384", "am", "wm", "view", "dalvik", "res")
        took = self.start(package)
        time.sleep(0.5)
        text = self.adb("shell", "atrace", "--async_stop")
        return took, slices(text, int(self.adb("shell", "pidof", package).split()[0])), text


def main():
    args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    args.add_argument("--driver", required=True)
    args.add_argument("--serial", default="emulator-5554")
    args.add_argument("--traces")
    args.add_argument("packages", nargs="+")
    args = args.parse_args()
    phone = Phone(args.driver, args.serial)
    for round_ in (1, 2, 3):
        for package in args.packages:
            runs = [phone.start(package) for _ in range(6)][1:]
            print(f"round {round_}  {package:<28} median {statistics.median(runs):>6.0f} ms  of {sorted(runs)}", flush=True)
        for package in args.packages:
            took, parts, text = phone.traced(package)
            if args.traces:
                with open(os.path.join(args.traces, f"{package}-{round_}.trace"), "w") as file:
                    file.write(text)
            print(f"trace {round_}  {package}: {took} ms")
            for begin, long, depth, name in parts:
                if long >= 4 and depth <= 5:
                    print(f"    {begin - parts[0][0]:>8.1f} {long:>8.1f} ms  {'  ' * depth}{name[:90]}")


if __name__ == "__main__":
    main()
