"""How to touch, set up and read each platform from outside the app. Standard library only."""

import base64
import contextlib
import functools
import http.client
import http.server
import json
import os
import re
import secrets
import shlex
import shutil
import socket
import struct
import subprocess
import tempfile
import threading
import time


def run(*command, binary=False):
    """The command's output. Raises RuntimeError with what it said when it fails."""
    done = subprocess.run(command, capture_output=True, timeout=120)
    if done.returncode:
        raise RuntimeError(f"{shlex.join(command)}: {(done.stderr or done.stdout).decode(errors='replace').strip()}")
    return done.stdout if binary else done.stdout.decode(errors="replace")


class Platform:
    """What the driver needs. A setting a platform lacks is named in `lacks`, with the reason."""

    name = ""
    input = "native"
    # Allowed ratio between how far the finger went and how far the page did.
    slack = (0.7, 1.3)
    lacks = {}
    # Whether a screenshot holds the system's status bar, whose clock moves on.
    status_bar = True
    # Whether `scion::motion::scroll_to` moves the platform's scroll view.
    scroll_from_code = True
    # Pixels per point, from the app's last report.
    scale = 1.0
    # Where a screenshot begins, in the points of the app's rects. A native screen begins at its own origin.
    origin = (0.0, 0.0)

    def synthetic_for(self, name, needs):
        """The kind of input the scenario runs on."""
        return self.input

    def launch(self):
        """Starts the app afresh."""

    def restore(self):
        """Puts back every setting that was changed. Runs whatever happened."""


class Android(Platform):
    """An emulator or phone, through adb."""

    name = "android"
    has_native_view = rotation = True
    package = "com.scion.native_input"
    activity = package + "/dev.scion.runner.ScionActivity"
    # Up to the largest the system's own settings offer.
    font_scale = (1.3, 2.0)
    # Known once the device has been asked; see `launch`.
    density = size = churn = (None,)
    dark = None
    lacks = {"fold": "name two states of a foldable with --fold-states (adb shell cmd device_state print-states)"}

    @staticmethod
    def arguments(parser):
        parser.add_argument("--serial", required=True, help="adb serial, such as emulator-5554")
        parser.add_argument("--apk", help="install this first")
        parser.add_argument("--fold-states", default="", help="device states of a foldable, such as 1,3")

    def __init__(self, args):
        self.adb = [shutil.which("adb") or os.path.expandvars("$ANDROID_HOME/platform-tools/adb"), "-s", args.serial]
        self.apk, self.fold = args.apk, [s for s in args.fold_states.split(",") if s]
        self.changed, self.first, self.log, self.new = [], {}, None, []

    def shell(self, *command):
        return run(*self.adb, "shell", *command).strip()

    def launch(self):
        if self.apk:
            run(*self.adb, "install", "-r", self.apk)
        for key in ("font_scale", "accelerometer_rotation", "user_rotation"):
            self.first[key] = self.shell("settings", "get", "system", key)
        self.first["night"] = self.shell("cmd", "uimode", "night").rpartition(":")[2].strip()
        self.first["density"] = wm(self.shell("wm", "density"))
        self.first["size"] = wm(self.shell("wm", "size"))
        physical, override = self.first["density"]
        now = int(override or physical)
        self.density = (round(now * 0.85), round(now * 1.2))
        # Points to pixels. Android allows at most twice the real width, so these stay below it.
        self.size = [f"{round(w * now / 160)}x{round(h * now / 160)}" for w, h in ((320, 640), (700, 1000), (800, 600))]
        self.dark = "no" if self.first["night"] == "yes" else "yes"
        self.churn = (("font_scale", 1.3), ("dark", self.dark), ("density", self.density[0]), ("rotation", "landscape"),
                      ("font_scale", 2.0), ("rotation", None), ("density", None), ("dark", None), ("font_scale", None))
        self.shell("input", "keyevent", "KEYCODE_WAKEUP")
        self.shell("wm", "dismiss-keyguard")
        self.shell("am", "force-stop", self.package)
        run(*self.adb, "logcat", "-c")
        self.log = subprocess.Popen([*self.adb, "logcat", "-v", "raw", "-s", "ScionAccept"], stdout=subprocess.PIPE, text=True, errors="replace")
        threading.Thread(target=lambda: self.new.extend(iter(self.log.stdout.readline, "")), daemon=True).start()
        self.shell("am", "start", "-W", "-n", self.activity)

    def lines(self):
        count = len(self.new)
        lines, self.new[:count] = self.new[:count], []
        return lines

    def tap(self, x, y):
        self.shell("input", "tap", *(str(round(v * self.scale)) for v in (x, y)))

    def drag(self, x0, y0, x1, y1):
        # Slow, so that hardly any fling is left when the finger lifts.
        duration = round(max(abs(x1 - x0), abs(y1 - y0)) * 8)
        self.shell("input", "touchscreen", "swipe", *(str(round(v * self.scale)) for v in (x0, y0, x1, y1)), str(duration))

    def set(self, setting, value):
        if setting not in self.changed:
            self.changed.append(setting)
        if setting == "font_scale":
            self.system("font_scale", value)
        elif setting == "density":
            self.shell("wm", "density", str(value or self.first["density"][1] or "reset"))
        elif setting == "size":
            self.shell("wm", "size", value or self.first["size"][1] or "reset")
            if not value:
                # Android keeps the navigation bar of the size before (its height and where its buttons are)
                # until the display turns. That is the system's, not the app's, so a comparison must not see it.
                time.sleep(2)
                self.system("accelerometer_rotation", 0)
                for turn in (1, 0):
                    self.system("user_rotation", turn)
                    time.sleep(3)
                self.system("user_rotation", None)
                self.system("accelerometer_rotation", None)
        elif setting == "dark":
            self.shell("cmd", "uimode", "night", value or self.first["night"])
        elif setting == "fold":
            self.shell("cmd", "device_state", "state", value or "reset")
        elif setting == "rotation":
            self.system("accelerometer_rotation", 0 if value else None)
            self.system("user_rotation", 1 if value else None)

    def system(self, key, value):
        value = self.first[key] if value is None else str(value)
        self.shell("settings", *(("delete", "system", key) if value == "null" else ("put", "system", key, value)))

    def leave(self):
        self.shell("input", "keyevent", "KEYCODE_HOME")
        time.sleep(3)
        self.shell("am", "start", "-W", "-n", self.activity)

    def screenshot(self):
        return run(*self.adb, "exec-out", "screencap", "-p", binary=True)

    def restore(self):
        restore_all(self)
        if self.log:
            self.log.terminate()


def wm(text):
    """(physical, override or None) of what `wm density` and `wm size` print."""
    found = dict(re.findall(r"(Physical|Override)[^:]*:\s*(\S+)", text))
    return found["Physical"], found.get("Override")


def restore_all(platform):
    """Every setting is tried, even when putting one back fails."""
    for setting in platform.changed:
        try:
            platform.set(setting, None)
        except (RuntimeError, OSError, subprocess.TimeoutExpired) as error:
            print(f"could not put back {setting}: {error}", flush=True)


class IOS(Platform):
    """An iOS Simulator: simctl for its settings, agent-device for the touches."""

    name = "ios"
    has_native_view = rotation = True
    bundle = "com.scion.native-input"
    # A lifted finger keeps the page gliding for a while, on top of the drag.
    slack = (0.6, 2.0)
    font_scale = ("extra-extra-extra-large", "accessibility-extra-extra-extra-large")
    dark, churn = None, ()
    lacks = {
        "density": "iOS has no display size setting that apps see change",
        "size": "the Simulator does not resize a window from a command; the rotation covers the wide layout",
        "fold": "no iOS device folds",
    }

    @staticmethod
    def arguments(parser):
        parser.add_argument("--udid", required=True)
        parser.add_argument("--app", help="install this .app first")
        parser.add_argument("--agent-device", required=True, help="command that touches this simulator, such as 'agent-device --udid <udid>'")

    def __init__(self, args):
        self.udid, self.app, self.agent = args.udid, args.app, shlex.split(args.agent_device)
        self.changed, self.first, self.log, self.read = [], {}, None, 0

    def simctl(self, verb, *rest, binary=False):
        return run("xcrun", "simctl", verb, self.udid, *rest, binary=binary)

    def launch(self):
        if self.app:
            self.simctl("install", self.app)
        for option in ("content_size", "appearance"):
            self.first[option] = self.simctl("ui", option).strip()
        self.dark = "light" if self.first["appearance"] == "dark" else "dark"
        self.churn = (("font_scale", self.font_scale[0]), ("dark", self.dark), ("rotation", "landscape"),
                      ("font_scale", self.font_scale[1]), ("rotation", None), ("dark", None), ("font_scale", None))
        self.log = os.path.join(self.simctl("get_app_container", self.bundle, "data").strip(), "tmp", "scion-accept.log")
        # What an earlier launch reported must not be read.
        with contextlib.suppress(FileNotFoundError):
            os.remove(self.log)
        run("xcrun", "simctl", "launch", "--terminate-running-process", self.udid, self.bundle)
        run(*self.agent, "open", self.bundle)

    def lines(self):
        try:
            with open(self.log, "rb") as log:
                log.seek(self.read)
                data = log.read()
        except FileNotFoundError:
            return []
        whole = data[:data.rfind(b"\n") + 1]
        self.read += len(whole)
        return whole.decode(errors="replace").splitlines()

    def tap(self, x, y):
        run(*self.agent, "press", str(round(x)), str(round(y)))

    def drag(self, x0, y0, x1, y1):
        far = max(abs(x1 - x0), abs(y1 - y0))
        run(*self.agent, "gesture", "pan", *(str(round(v)) for v in (x0, y0, x1 - x0, y1 - y0, far * 10)))

    def set(self, setting, value):
        if setting not in self.changed:
            self.changed.append(setting)
        if setting == "font_scale":
            self.simctl("ui", "content_size", value or self.first["content_size"])
        elif setting == "dark":
            self.simctl("ui", "appearance", value or self.first["appearance"])
        elif setting == "rotation":
            run(*self.agent, "orientation", "landscape-left" if value else "portrait")

    def leave(self):
        run(*self.agent, "home")
        time.sleep(3)
        run("xcrun", "simctl", "launch", self.udid, self.bundle)

    def screenshot(self):
        with tempfile.TemporaryDirectory() as folder:
            path = os.path.join(folder, "screen.png")
            self.simctl("io", "screenshot", "--type=png", path)
            with open(path, "rb") as picture:
                return picture.read()

    def restore(self):
        restore_all(self)


class Web(Platform):
    """Chrome, headless unless asked otherwise, through its DevTools protocol."""

    name = "web"
    status_bar = False
    size = ("393x852", "834x1194")
    dark = "other"
    churn = (("size", "834x1194"), ("dark", "other"), ("size", "393x852"), ("dark", None), ("size", None))
    scroll_from_code = False
    lacks = {
        "has_native_view": "the browser has no host-first native view",
        "scroll_from_code": "the web host does not scroll from code yet",
        "font_scale": "the web shell always reports a text scale of 1",
        "density": "a page does not see the display size change apart from its scale",
        "rotation": "a browser window does not turn; the window sizes cover the layout",
        "fold": "no foldable browser window",
    }

    @staticmethod
    def arguments(parser):
        parser.add_argument("--dist", required=True, help="what `scion web build` wrote")
        parser.add_argument("--chrome", default="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")
        parser.add_argument("--show", action="store_true", help="open a window")

    def __init__(self, args):
        self.args, self.changed, self.read = args, [], 0
        self.server = self.browser = self.page = self.profile = None
        self.now = {"size": "375x812", "dark": False}

    def synthetic_for(self, name, needs):
        # A script hides the page: no browser command sends a headless page to the background.
        return "synthetic" if needs == "leave" else self.input

    def launch(self):
        handler = functools.partial(Quiet, directory=self.args.dist)
        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.profile = tempfile.mkdtemp(prefix="native-input-chrome-")
        self.browser = subprocess.Popen(
            [self.args.chrome, *([] if self.args.show else ["--headless=new"]), "--remote-debugging-port=0", "--no-first-run",
             "--no-default-browser-check", f"--user-data-dir={self.profile}", "about:blank"],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        port = self.wait_for(lambda: read_port(os.path.join(self.profile, "DevToolsActivePort")), "Chrome to listen")
        target = self.wait_for(lambda: next((t for t in targets(port) if t["type"] == "page"), None), "a page")
        self.page = DevTools(target["webSocketDebuggerUrl"])
        self.page.send("Emulation.setDeviceMetricsOverride", width=1200, height=1500, deviceScaleFactor=2, mobile=False)
        self.page.send("Emulation.setTouchEmulationEnabled", enabled=True)
        self.page.send("Page.navigate", url=f"http://127.0.0.1:{self.server.server_address[1]}/")
        self.wait_for(lambda: self.evaluate("(window.scionAcceptance || []).length"), "the first report")

    @staticmethod
    def wait_for(ready, what, patience=40):
        until = time.monotonic() + patience
        while time.monotonic() < until:
            found = ready()
            if found:
                return found
            time.sleep(0.1)
        raise RuntimeError(f"waited {patience} s for {what}")

    def evaluate(self, script):
        answer = self.page.send("Runtime.evaluate", expression=script, returnByValue=True, awaitPromise=True)
        if "exceptionDetails" in answer:
            raise RuntimeError(f"the page threw: {answer['exceptionDetails']}")
        return answer["result"].get("value")

    def lines(self):
        lines = self.evaluate(f"(window.scionAcceptance || []).slice({self.read})") or []
        self.read += len(lines)
        return lines

    def touch(self, kind, *points):
        self.page.send("Input.dispatchTouchEvent", type=kind, touchPoints=[{"x": x, "y": y} for x, y in points])

    def tap(self, x, y):
        self.touch("touchStart", (x, y))
        time.sleep(0.05)
        self.touch("touchEnd")

    def drag(self, x0, y0, x1, y1):
        steps = 40
        self.touch("touchStart", (x0, y0))
        for i in range(1, steps + 1):
            self.touch("touchMove", (x0 + (x1 - x0) * i / steps, y0 + (y1 - y0) * i / steps))
            time.sleep(0.016)
        # Rest before lifting: no fling.
        time.sleep(0.2)
        self.touch("touchEnd")

    def click(self, selector):
        x, y = self.evaluate(f"(() => {{ const b = document.querySelector({json.dumps(selector)}).getBoundingClientRect();"
                             " return [b.x + b.width / 2, b.y + b.height / 2]; })()")
        for kind in ("mousePressed", "mouseReleased"):
            self.page.send("Input.dispatchMouseEvent", type=kind, x=x, y=y, button="left", clickCount=1)

    def set(self, setting, value):
        if setting not in self.changed:
            self.changed.append(setting)
        if setting == "size":
            wanted = value or "375x812"
            if wanted != self.now["size"]:
                self.click(f'button[data-preset="{wanted}"]')
                self.now["size"] = wanted
        elif setting == "dark" and bool(value) != self.now["dark"]:
            self.click("#theme-toggle")
            self.now["dark"] = bool(value)

    def leave(self):
        hide = "Object.defineProperty(document, 'hidden', {{ configurable: true, get: () => {} }}); document.dispatchEvent(new Event('visibilitychange'));"
        self.evaluate(hide.format("true"))
        time.sleep(2)
        self.evaluate(hide.format("false") + " delete document.hidden;")

    def screenshot(self):
        # The app alone: around it the shell shows its log, which grows. The mouse rests elsewhere.
        clip = self.evaluate("(() => { const b = document.getElementById('scion-root').getBoundingClientRect();"
                             " return { x: b.x, y: b.y, width: b.width, height: b.height, scale: 1 }; })()")
        self.origin = (clip["x"], clip["y"])
        return base64.b64decode(self.page.send("Page.captureScreenshot", format="png", clip=clip)["data"])

    def restore(self):
        if self.browser:
            self.browser.terminate()
            try:
                self.browser.wait(10)
            except subprocess.TimeoutExpired:
                self.browser.kill()
        if self.server:
            self.server.shutdown()
        if self.profile:
            shutil.rmtree(self.profile, ignore_errors=True)


class Quiet(http.server.SimpleHTTPRequestHandler):
    """A file server that keeps out of the results."""

    def log_message(self, *_):
        pass


def read_port(path):
    """The port Chrome wrote down, once it has."""
    try:
        with open(path, encoding="ascii") as file:
            return int(file.readline())
    except (FileNotFoundError, ValueError):
        return None


def targets(port):
    """Chrome's open pages."""
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
    connection.request("GET", "/json/list")
    return json.loads(connection.getresponse().read())


class DevTools:
    """A WebSocket that sends one command and waits for its answer."""

    def __init__(self, url):
        host, _, path = url.removeprefix("ws://").partition("/")
        name, _, port = host.partition(":")
        self.socket = socket.create_connection((name, int(port)), timeout=60)
        self.stream = self.socket.makefile("rb")
        key = base64.b64encode(secrets.token_bytes(16)).decode()
        self.socket.sendall(f"GET /{path} HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
                            f"Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n".encode())
        answer = self.stream.readline()
        if b" 101 " not in answer:
            raise RuntimeError(f"Chrome refused the connection: {answer!r}")
        while self.stream.readline().strip():
            pass
        self.id = 0

    def send(self, method, **params):
        self.id += 1
        self.socket.sendall(frame(json.dumps({"id": self.id, "method": method, "params": params}).encode()))
        while True:
            message = json.loads(self.receive())
            # Anything else is an event nobody asked for.
            if message.get("id") == self.id:
                if "error" in message:
                    raise RuntimeError(f"{method}: {message['error']}")
                return message["result"]

    def receive(self):
        """The next whole text message."""
        message = b""
        while True:
            last, code, body = read_frame(self.stream)
            if code == 8:
                raise RuntimeError("Chrome closed the connection")
            if code == 9:
                self.socket.sendall(frame(body, 10))
            elif code in (0, 1):
                message += body
                if last:
                    return message


def frame(body, code=1):
    """One client frame, masked as the protocol wants."""
    mask, size = secrets.token_bytes(4), len(body)
    head = struct.pack(">BB", 0x80 | code, 0x80 | size) if size < 126 else (
        struct.pack(">BBH", 0x80 | code, 0x80 | 126, size) if size < 65536 else struct.pack(">BBQ", 0x80 | code, 0x80 | 127, size))
    return head + mask + bytes(b ^ mask[i & 3] for i, b in enumerate(body))


def read_frame(stream):
    """(last, opcode, body) of one server frame."""
    first, second = stream.read(2)
    size = second & 127
    if size == 126:
        size, = struct.unpack(">H", stream.read(2))
    elif size == 127:
        size, = struct.unpack(">Q", stream.read(8))
    return bool(first & 0x80), first & 15, stream.read(size)
